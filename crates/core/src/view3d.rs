//! The 3D view: the model as solids (walls with their doors and windows cut out, floor slabs and
//! ceilings with the shafts through them cut out, door and window panels, columns, stairs' steps, roofs' slopes) in an axonometric projection, as Revit's default 3D view shows it. A
//! depth buffer keeps the nearest surface at each pixel; faces are shaded by how they turn to
//! the light, and an edge is drawn wherever the plane a pixel shows changes, so coplanar faces
//! (joined walls' tops, a face's triangles) read as one. The picture keeps which element each
//! pixel shows, for picking. Sections and elevations use the same pictures, clipped at their
//! line and in hidden line, and cut the same solids.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use crate::geom::{self, P2};
use crate::graphics::{Look, VisualStyle};
use crate::model::{Element, Id, Layer, Model, TOL};
use crate::paint;
use crate::render::{PAPER, Rgb, clip};
use crate::stairs;
use crate::texture::Sampler;
use crate::walls::{self, Axis, Plane};

pub mod background;
pub mod gpu;

// Tests turn the pool off, on their own thread, to compare a picture drawn on every core with one drawn on one.
#[cfg(test)]
thread_local! {
    static SERIAL_RENDERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Shared CPU rendering workers, bounded so background work leaves input and I/O capacity.
fn render_pool() -> Option<&'static rayon::ThreadPool> {
    #[cfg(test)]
    if SERIAL_RENDERING.with(|serial| serial.get()) {
        return None;
    }
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(1, usize::from).saturating_sub(1).clamp(1, 8);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|n| format!("bimcraft-render-{n}")).build().ok()
    })
    .as_ref()
}

/// The smallest picture, in pixels, whose bands the render pool is asked to draw: below it the pool costs more than it saves.
/// Small windows and scenes asked for the pool before, and went without.
const POOL_PIXELS: usize = 64 * 64;

/// A model point in mm: x east, y north, z up.
pub type P3 = [f64; 3];

/// Revit's default 3D view looks from the south-east, from above.
pub const AZIMUTH: f64 = -45.0;
pub const ELEVATION: f64 = 30.0;
/// The largest picture, in px a side.
pub const MAX_SIDE: u32 = 4096;

/// How much of the view's pixels a processor picture is made from: all of them at rest, half of them on each axis while the
/// camera moves. A half picture is stretched over the view, so it covers the same model with a quarter of the pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureScale {
    Full,
    Half,
}

impl PictureScale {
    /// The picture's size for a view of `(w, h)` pixels: the same, or half, at least one pixel a side.
    pub fn size(self, (w, h): (u32, u32)) -> (u32, u32) {
        match self {
            PictureScale::Full => (w.max(1), h.max(1)),
            PictureScale::Half => ((w / 2).max(1), (h / 2).max(1)),
        }
    }

    /// Whether this is the view's own size.
    pub fn is_full(self) -> bool {
        self == PictureScale::Full
    }

    /// `cam` looking at the same model through the same lens, but taking a picture of this scale's size.
    fn camera(self, cam: &Camera) -> Camera {
        if self.is_full() {
            return *cam;
        }
        let (w, h) = self.size((cam.width, cam.height));
        let mut scaled = cam.sized(w, h, cam.lens);
        // A parallel camera's scale is pixels per mm, so a smaller picture must take fewer pixels per mm; `sized` keeps it.
        if cam.focal().is_none() {
            scaled.scale = cam.scale * f64::from(w) / f64::from(cam.width.max(1));
        }
        scaled
    }
}
/// Where faces meet.
pub const EDGE: Rgb = Rgb(48, 48, 48);
/// What a level's plane is outlined in.
const DATUM: Rgb = Rgb(60, 100, 150);
const WALL: Rgb = Rgb(236, 236, 232);
const SLAB: Rgb = Rgb(214, 214, 210);
/// A stair's headroom, the room clear over it, seen through.
const HEADROOM: Rgb = Rgb(110, 165, 230);
const DOOR: Rgb = Rgb(198, 168, 128);
const GLASS: Rgb = Rgb(166, 200, 228);
const ROOF: Rgb = Rgb(176, 118, 96);
const CEILING: Rgb = Rgb(244, 242, 236);
const MASS: Rgb = Rgb(158, 190, 224);
const RAIL: Rgb = Rgb(120, 122, 128);
/// A beam, a footing, a structural column made of nothing the library has.
const STRUCTURE: Rgb = Rgb(182, 184, 190);
/// Steel, darker than the concrete round it.
const REBAR: Rgb = Rgb(92, 96, 104);
/// A component's form made of nothing the library has.
const COMPONENT: Rgb = Rgb(214, 204, 188);
/// Room around a fitted model, px.
const MARGIN: f64 = 30.0;

/// How a 3D view draws its edges and shadows, as Revit's Graphic Display Options: the lines where its surfaces meet (in
/// Shaded; Hidden Line always draws them), a silhouette `silhouette` px wide round what stands in front of what is further off
/// or of nothing (0 for none), and ambient shadows, the soft dark where faces meet inside a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayOptions {
    #[serde(default = "shown")]
    pub edges: bool,
    #[serde(default, skip_serializing_if = "is_none")]
    pub silhouette: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ambient_shadows: bool,
}

fn shown() -> bool {
    true
}

fn is_none(px: &u32) -> bool {
    *px == 0
}

impl Default for DisplayOptions {
    fn default() -> DisplayOptions {
        DisplayOptions { edges: true, silhouette: 0, ambient_shadows: false }
    }
}

impl DisplayOptions {
    pub fn is_default(&self) -> bool {
        *self == DisplayOptions::default()
    }
}

/// The widest silhouette, px.
pub const MAX_SILHOUETTE: u32 = 10;
/// How far apart in depth two neighbouring pixels on different planes must be for a silhouette between them: four pixels'
/// worth, more than the slope of any face but one seen nearly edge on.
const OUTLINE_GAP: f64 = 4.0;
/// Where ambient shadows look round a pixel for what rises toward the eye about it: the pixels across from each other at
/// these offsets, on four lines through it at two reaches (the card's `AMBIENT` is the same).
const AMBIENT: [(i32, i32); 8] = [(12, 0), (0, 12), (8, 8), (8, -8), (6, 0), (0, 6), (4, 4), (4, -4)];
/// A neighbour further off in depth than this many pixels' worth a pixel is on something else (in front, or behind), not
/// the corner the pixel is in.
const AMBIENT_REACH: f64 = 4.0;
/// How dark the deepest ambient shadow is: the share of the light it takes.
const AMBIENT_DARK: f64 = 0.6;

pub(crate) fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn mul(a: P3, k: f64) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub(crate) fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub(crate) fn unit(a: P3) -> P3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { mul(a, 1.0 / l) } else { [0.0; 3] }
}

/// A triangle of an element's surface; on a curved one, which (its element's, and which of its
/// curved surfaces: a wall's outside or inside, a component's by its first triangle's place in the
/// scene), so the facets read as one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tri {
    pub(crate) p: [P3; 3],
    owner: Id,
    color: Rgb,
    /// The skin of its material ([`skin`]): in the low 22 bits the texture over its colour, one more than where the material
    /// is in the library, 0 for none; in the next 2 the part of a curtain wall it is of ([`part_of`]), 0 for none; in the high
    /// 8, how see-through the material is, percent.
    tex: u32,
    pub(crate) curve: Option<(Id, usize)>,
    /// The flat face of its element's mesh it is a triangle of, as `facets` numbers one; none on a curved surface, which
    /// `curve` names, and none where the mesh gave it no face. Two faces in one plane are two, so what a pick and a work plane
    /// take is the face clicked, not every triangle lying level with it.
    face: Option<u32>,
    /// Its form's Visibility Settings, packed with its component's x axis ([`crate::family::visibility::packed`]); 0 for
    /// anything drawn in every view.
    vis: u32,
    /// What part of its element it is, where the element has parts a view shows apart (a stair's: [`StairPart::tag`]);
    /// 0, the whole.
    part: u8,
}

impl Default for Tri {
    fn default() -> Tri {
        Tri { p: [[0.0; 3]; 3], owner: 0, color: Rgb(0, 0, 0), tex: 0, curve: None, face: None, vis: 0, part: 0 }
    }
}

/// The bits of a skin that hold the texture.
const TEXTURE: u32 = 0x003f_ffff;
/// The bits of a skin that say which part of a curtain wall it is on, so a view hides and paints panels and mullions apart
/// though the triangle's owner is their wall, at no cost to a triangle's size.
const PART: u32 = 0x00c0_0000;
const PANEL: u32 = 0x0040_0000;
const MULLION: u32 = 0x0080_0000;

/// The part of a curtain wall a skin is on, if any.
fn part_of(tex: u32) -> Option<crate::curtain::PartKind> {
    match tex & PART {
        PANEL => Some(crate::curtain::PartKind::Panel),
        MULLION => Some(crate::curtain::PartKind::Mullion),
        _ => None,
    }
}

impl Tri {
    /// The texture over its colour, 0 for none.
    fn texture(&self) -> u32 {
        self.tex & TEXTURE
    }

    /// How see-through its material makes it, percent.
    fn clearness(&self) -> u8 {
        (self.tex >> 24).min(100) as u8
    }

    /// How see-through it is in `look`: as much as its material, or the view makes it, whichever is more. A view's own
    /// override counts only where it changes the picture.
    pub(crate) fn alpha(&self, look: &Look) -> u8 {
        let view = if look.is_plain() { 0 } else { look.transparency_of(self.curtain_part(), self.owner) };
        self.clearness().max(view)
    }

    /// The part of a curtain wall it is of, if any.
    fn curtain_part(&self) -> Option<crate::curtain::PartKind> {
        part_of(self.tex)
    }

    /// Whether `look` draws it: its element and the part of it it is (a stair's, by its tag), and if it's a curtain wall's
    /// part, that part.
    fn seen_in(&self, look: &Look) -> bool {
        look.shows_part(self.owner, self.part)
            && look.forms_show(self.vis, false)
            && self.curtain_part().is_none_or(|k| look.shows_curtain_part(k))
    }

    /// The colour `look` shades it in.
    fn surface(&self, look: &Look) -> Rgb {
        look.surface_of(self.curtain_part(), self.owner, self.color)
    }

    /// The colour of its edges in `look`.
    fn edge(&self, look: &Look, base: Rgb) -> Rgb {
        look.edge_of(self.curtain_part(), self.owner, base)
    }
}

/// A wall's plan frame: its start, along it, and square to it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    o: P2,
    u: P2,
    n: P2,
}

impl Frame {
    /// A box from `a.0` to `a.1` along, `c.0` to `c.1` across and `z.0` to `z.1` up.
    fn cuboid(&self, out: &mut Vec<Tri>, owner: Id, (color, tex): (Rgb, u32), a: (f64, f64), c: (f64, f64), z: (f64, f64)) {
        let at = |a: f64, c: f64, z: f64| {
            let p = self.o + self.u * a + self.n * c;
            [p.0, p.1, z]
        };
        let v = [
            at(a.0, c.0, z.0),
            at(a.1, c.0, z.0),
            at(a.1, c.1, z.0),
            at(a.0, c.1, z.0),
            at(a.0, c.0, z.1),
            at(a.1, c.0, z.1),
            at(a.1, c.1, z.1),
            at(a.0, c.1, z.1),
        ];
        for [i, j, k, l] in [[0, 1, 2, 3], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
            out.push(Tri { p: [v[i], v[j], v[k]], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
            out.push(Tri { p: [v[i], v[k], v[l]], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
        }
    }
}

/// A solid of the model: a box (a door's leaf, a window's glass, a stair's step); a slab: a flat
/// face, level or sloped, and what lies up to `rise` mm above it (a floor, a column, a roof's
/// slope); a prism: a ring in plan from one plane up to another (a wall's part; of a curved wall,
/// with its centre and its centre line's radius, its faces being one surface each); or triangles
/// (a component's form, which sections show and don't cut; a round run's tube, convex, which they do, as `cut` says): a round
/// one's sides, past `caps`, are one curved surface; any other's facets that turn little where they meet are ([`facets`]). A
/// `shared` round one's sides are one surface with the sides of its owner's other shared meshes: a lofted curved wall's faces,
/// each strip of it a piece of its own, shade and edge as one, as an upright curved wall's do.
#[derive(Clone, PartialEq)]
pub(crate) enum Solid {
    Box { owner: Id, color: Rgb, tex: u32, frame: Frame, a: (f64, f64), c: (f64, f64), z: (f64, f64) },
    Slab { owner: Id, color: Rgb, tex: u32, face: Vec<P3>, rise: f64 },
    Prism { owner: Id, color: Rgb, tex: u32, ring: Vec<P2>, bottom: Plane, top: Plane, curve: Option<(P2, f64)>, part: u8, vis: u32 },
    Mesh { owner: Id, color: Rgb, tex: u32, tris: Vec<[P3; 3]>, caps: usize, round: bool, shared: bool, cut: bool, vis: u32, part: u8 },
}

/// Retained geometry with per-snapshot appearance. Copying prepared work shares
/// triangle/outline storage; applying paint happens only when making a scene.
#[derive(Clone)]
pub(crate) enum Prepared {
    Owned(Solid),
    Shared { geometry: Arc<Solid>, paint: Option<(Rgb, u32)> },
}

impl From<Solid> for Prepared {
    fn from(solid: Solid) -> Self {
        Self::Owned(solid)
    }
}

impl std::ops::Deref for Prepared {
    type Target = Solid;
    fn deref(&self) -> &Solid {
        match self {
            Self::Owned(solid) => solid,
            Self::Shared { geometry, .. } => geometry,
        }
    }
}

impl Prepared {
    /// Whether it is `solid`, painted as it is.
    pub(crate) fn is(&self, solid: &Solid) -> bool {
        match self {
            Self::Owned(own) => own == solid,
            Self::Shared { geometry, paint: None } => **geometry == *solid,
            Self::Shared { .. } => self.painted() == *solid,
        }
    }

    fn painted(&self) -> Solid {
        let mut solid = (**self).clone();
        if let Self::Shared { paint: Some((color, tex)), .. } = self {
            match &mut solid {
                Solid::Box { color: c, tex: t, .. }
                | Solid::Slab { color: c, tex: t, .. }
                | Solid::Prism { color: c, tex: t, .. }
                | Solid::Mesh { color: c, tex: t, .. } => (*c, *t) = (*color, *tex),
            }
        }
        solid
    }
}

/// Preserve the uncached renderer's original contiguous storage. Cached preparation
/// may mix owned and shared geometry without converting the full oracle's buffer.
pub(crate) enum PreparedSolids {
    Owned(Vec<Solid>),
    Cached(Vec<Prepared>),
}

impl PreparedSolids {
    fn slices(&self, range: std::ops::Range<usize>) -> (&[Solid], &[Prepared]) {
        match self {
            Self::Owned(solids) => (solids.get(range).unwrap_or_default(), &[]),
            Self::Cached(solids) => (&[], solids.get(range).unwrap_or_default()),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Owned(solids) => solids.len(),
            Self::Cached(solids) => solids.len(),
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Solid> {
        self.in_range(0..self.len())
    }

    /// Where element `id`'s are, they being in the order of the elements that own them.
    pub(crate) fn of_owner(&self, id: Id) -> std::ops::Range<usize> {
        fn of<T>(v: &[T], owner: impl Fn(&T) -> Id, id: Id) -> std::ops::Range<usize> {
            v.partition_point(|s| owner(s) < id)..v.partition_point(|s| owner(s) <= id)
        }
        match self {
            Self::Owned(v) => of(v, Solid::owner, id),
            Self::Cached(v) => of(v, |p| p.owner(), id),
        }
    }

    /// Each of `edits` made: the solids in its range, the ranges in order and apart, replaced by its own.
    pub(crate) fn splice(&mut self, edits: Vec<(std::ops::Range<usize>, Vec<Solid>)>) {
        fn splice<T>(v: &mut Vec<T>, edits: Vec<(std::ops::Range<usize>, Vec<Solid>)>, make: impl Fn(Solid) -> T) {
            // As many as there were, each in place.
            if edits.iter().all(|(r, new)| r.len() == new.len()) {
                for (r, new) in edits {
                    for (slot, s) in v.get_mut(r).unwrap_or_default().iter_mut().zip(new) {
                        *slot = make(s);
                    }
                }
                return;
            }
            // Else all moved once into a list of the new length.
            let grown: usize = edits.iter().map(|(_, new)| new.len()).sum();
            let old = std::mem::take(v);
            let mut out = Vec::with_capacity(old.len() + grown);
            let (mut it, mut at) = (old.into_iter(), 0);
            for (r, new) in edits {
                out.extend(it.by_ref().take(r.start.saturating_sub(at)));
                it.by_ref().take(r.len()).for_each(drop);
                out.extend(new.into_iter().map(&make));
                at = r.end.max(at);
            }
            out.extend(it);
            *v = out;
        }
        match self {
            Self::Owned(v) => splice(v, edits, |s| s),
            Self::Cached(v) => splice(v, edits, Prepared::Owned),
        }
    }

    /// Whether those in `range` are `solids`.
    pub(crate) fn are(&self, range: std::ops::Range<usize>, solids: &[Solid]) -> bool {
        let (owned, cached) = self.slices(range);
        if !owned.is_empty() {
            return owned == solids;
        }
        cached.len() == solids.len() && cached.iter().zip(solids).all(|(p, s)| p.is(s))
    }

    pub(crate) fn in_range(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = &Solid> {
        let (owned, cached) = self.slices(range);
        owned.iter().chain(cached.iter().map(|s| &**s))
    }

    pub(crate) fn painted(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = Solid> {
        let (owned, cached) = self.slices(range);
        owned.iter().cloned().chain(cached.iter().map(Prepared::painted))
    }
}

mod caps;
mod fragments;
mod screen;
mod tris;
mod update;
pub use caps::{CapSource, CapTri, Caps};
pub use fragments::{FragmentStats, SectionCache};
pub(crate) use update::{Kept, Made as MadeAgain, Reach, draws, made_again};

pub(crate) type PreparedMade = (Vec<Prepared>, Vec<(Id, Vec<P3>)>, Vec<Option<[P3; 2]>>);

/// A level slab: `ring` from `z.0` up to `z.1`.
/// The plane through three points with their heights; none when they're in a line in plan.
fn plane3((a, za): (P2, f64), (b, zb): (P2, f64), (c, zc): (P2, f64)) -> Option<Plane> {
    let (u, v) = (b - a, c - a);
    let den = u.cross(v);
    if den.abs() < 1e-9 {
        return None;
    }
    let (du, dv) = (zb - za, zc - za);
    // g · u = du, g · v = dv.
    let g = P2((du * v.1 - dv * u.1) / den, (dv * u.0 - du * v.0) / den);
    Some(Plane { z: za - g.dot(a), g })
}

fn slab(owner: Id, color: Rgb, ring: &[P2], z: (f64, f64)) -> Solid {
    Solid::Slab { owner, color, tex: 0, face: ring.iter().map(|p| [p.0, p.1, z.0]).collect(), rise: z.1 - z.0 }
}

/// The triangles of the box through `c`, its corners counter-clockwise: four at its bottom, then four at its top.
fn box_triangles(c: &[P3; 8]) -> Vec<[P3; 3]> {
    let quad = |a: usize, b: usize, e: usize, d: usize| [[c[a], c[b], c[e]], [c[a], c[e], c[d]]];
    let faces = [quad(0, 3, 2, 1), quad(4, 5, 6, 7), quad(0, 1, 5, 4), quad(1, 2, 6, 5), quad(2, 3, 7, 6), quad(3, 0, 4, 7)];
    faces.into_iter().flatten().collect()
}

/// A framing system's box in the model: its host's, its path's, its members', or its own `at` point. None where it has
/// nothing to place it by.
fn system_box(m: &Model, sys: &crate::model::FramingSystem) -> Option<([f64; 3], [f64; 3])> {
    if sys.envelope.is_some() || sys.outline.is_some() {
        return m.framing_system_box(sys);
    }
    let mut pts: Vec<P3> = Vec::new();
    let mut z: Option<(f64, f64)> = None;
    if let Some(host) = sys.host.and_then(|g| m.elements.id(g)) {
        match m.elements.get(host) {
            Some(Element::Wall(w)) => {
                let ring = walls::outline(m, host);
                pts.extend(ring.iter().map(|q| [q.0, q.1, m.base_z(w)]));
                pts.extend(ring.iter().map(|q| [q.0, q.1, m.top_z(w)]));
            }
            Some(Element::Floor(f)) => {
                z = Some((m.elevation(f.level), m.elevation(f.level) + m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness)));
                pts.extend(f.boundary.iter().map(|q| [q.0, q.1, 0.0]));
            }
            Some(Element::Roof(r)) => {
                z = Some((m.elevation(r.level), m.elevation(r.level) + m.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness)));
                pts.extend(m.roof_outline(r).iter().map(|q| [q.0, q.1, 0.0]));
            }
            Some(Element::Ceiling(c)) => {
                z = Some((m.elevation(c.level) + c.offset, m.elevation(c.level) + c.offset));
                pts.extend(c.boundary.iter().map(|q| [q.0, q.1, 0.0]));
            }
            _ => {}
        }
    }
    if pts.is_empty()
        && let Some([a, b]) = sys.path
    {
        z = Some((0.0, 300.0));
        pts = vec![[a.0, a.1, 0.0], [b.0, b.1, 0.0]];
    }
    if pts.is_empty() {
        for g in &sys.members {
            if let Some(Element::FramingMember(mb)) = m.elements.get(*g) {
                pts.extend(mb.corners());
            }
        }
    }
    if pts.is_empty() {
        let [x, y] = sys.at.unwrap_or([0.0, 0.0]);
        z = Some((0.0, 300.0));
        let at = P2(x, y);
        pts.extend(
            [at + P2(-300.0, -300.0), at + P2(300.0, -300.0), at + P2(300.0, 300.0), at + P2(-300.0, 300.0)]
                .into_iter()
                .map(|q| [q.0, q.1, 0.0]),
        );
    }
    let first = *pts.first()?;
    let (mut lo, mut hi) = (first, first);
    for p in &pts {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    if let Some((bottom, top)) = z {
        lo[2] = lo[2].min(bottom);
        hi[2] = hi[2].max(top);
    }
    // A point or a line still needs a box a person can see: at least a hand's width each way.
    for i in 0..3 {
        if hi[i] - lo[i] < 100.0 {
            let mid = (lo[i] + hi[i]) / 2.0;
            lo[i] = mid - 50.0;
            hi[i] = mid + 50.0;
        }
    }
    Some((lo, hi))
}

/// The triangles of a framing system's contour: thin rods along the dashed box through `lo` and `hi`.
fn system_solids(m: &Model, owner: Id, sys: &crate::model::FramingSystem) -> Vec<Solid> {
    let Some((lo, hi)) = system_box(m, sys) else { return Vec::new() };
    let color = Rgb(72, 120, 190);
    let mut tris = Vec::new();
    let corners = [
        [lo[0], lo[1], lo[2]],
        [hi[0], lo[1], lo[2]],
        [hi[0], hi[1], lo[2]],
        [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]],
        [hi[0], lo[1], hi[2]],
        [hi[0], hi[1], hi[2]],
        [lo[0], hi[1], hi[2]],
    ];
    for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
        let (a, b) = (corners[a], corners[b]);
        // Four dashes an edge, each with a gap after it.
        for k in 0..4 {
            let t0 = k as f64 / 4.0;
            let t1 = t0 + 0.6 / 4.0;
            let p = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t0);
            let q = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t1);
            tris.extend(rod_triangles(p, q, 7.0));
        }
    }
    vec![Solid::Mesh { owner, color, tex: 0, tris, caps: 0, round: false, shared: false, cut: false, vis: 0, part: 0 }]
}

/// A square rod of radius `r` between two points, as triangles.
fn rod_triangles(a: P3, b: P3, r: f64) -> Vec<[P3; 3]> {
    let axis = unit(sub(b, a));
    let up = if axis[2].abs() > 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let w = unit(cross(up, axis));
    let d = cross(axis, w);
    let mut c = [[0.0; 3]; 8];
    for (i, p) in [a, b].into_iter().enumerate() {
        for (k, (sw, sd)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
            c[i * 4 + k] =
                [p[0] + w[0] * r * sw + d[0] * r * sd, p[1] + w[1] * r * sw + d[1] * r * sd, p[2] + w[2] * r * sw + d[2] * r * sd];
        }
    }
    box_triangles(&c)
}

fn plan(face: &[P3]) -> Vec<P2> {
    face.iter().map(|p| P2(p[0], p[1])).collect()
}

impl Solid {
    pub(crate) fn owner(&self) -> Id {
        match self {
            Solid::Box { owner, .. } | Solid::Slab { owner, .. } | Solid::Prism { owner, .. } | Solid::Mesh { owner, .. } => *owner,
        }
    }

    /// Its triangles, as the scene would take them.
    #[cfg(test)]
    pub(crate) fn triangles(&self) -> Vec<[P3; 3]> {
        let mut made = Vec::new();
        self.tris(&mut made);
        made.into_iter().map(|t| t.p).collect()
    }

    /// What part of its element it is (a stair's, by its tag); 0, the whole.
    pub(crate) fn part(&self) -> u8 {
        match self {
            Solid::Prism { part, .. } | Solid::Mesh { part, .. } => *part,
            _ => 0,
        }
    }

    /// Whether `look` draws it: its element, and if it's a curtain wall's part, that part.
    pub(crate) fn seen_in(&self, look: &Look) -> bool {
        let (Solid::Box { tex, .. } | Solid::Slab { tex, .. } | Solid::Prism { tex, .. } | Solid::Mesh { tex, .. }) = self;
        look.shows_part(self.owner(), self.part()) && part_of(*tex).is_none_or(|k| look.shows_curtain_part(k))
    }

    #[cfg(test)]
    pub(crate) fn color(&self) -> Rgb {
        match self {
            Solid::Box { color, .. } | Solid::Slab { color, .. } | Solid::Prism { color, .. } | Solid::Mesh { color, .. } => *color,
        }
    }

    /// Its form's Visibility Settings, packed ([`crate::family::visibility::packed`]), or a framed wall's piece's mark
    /// ([`crate::family::visibility::MEMBER`], `FRAMED`): 0 for anything drawn in every view.
    pub(crate) fn vis(&self) -> u32 {
        match self {
            Solid::Mesh { vis, .. } | Solid::Prism { vis, .. } => *vis,
            _ => 0,
        }
    }

    /// From its bottom to its top.
    pub(crate) fn heights(&self) -> (f64, f64) {
        match self {
            Solid::Box { z, .. } => *z,
            Solid::Slab { face, rise, .. } => {
                let (lo, hi) = face.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
                (lo, hi + rise)
            }
            Solid::Prism { ring, bottom, top, .. } => {
                ring.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(bottom.at(*q)), hi.max(top.at(*q))))
            }
            Solid::Mesh { tris, .. } => tris.iter().flatten().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2]))),
        }
    }

    /// Its bottom and top over plan point `q`.
    pub(crate) fn z_at(&self, q: P2) -> (f64, f64) {
        match self {
            Solid::Box { z, .. } => *z,
            Solid::Slab { face, rise, .. } => {
                // The face's plane, by Newell's normal, over `q`.
                let n = face.iter().zip(face.iter().cycle().skip(1)).fold([0.0; 3], |n, (a, b)| add(n, cross(*a, *b)));
                let o = face.first().copied().unwrap_or_default();
                let z = if n[2].abs() > 1e-9 { o[2] - (n[0] * (q.0 - o[0]) + n[1] * (q.1 - o[1])) / n[2] } else { o[2] };
                (z, z + rise)
            }
            Solid::Prism { bottom, top, .. } => (bottom.at(q), top.at(q)),
            // Its triangles' heights over `q`, lowest and highest; off it, all of it.
            Solid::Mesh { tris, .. } => {
                let zs = tris.iter().filter_map(|[a, b, c]| {
                    let (pa, pb, pc) = (P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1]));
                    let det = (pb - pa).cross(pc - pa);
                    if det.abs() < 1e-9 {
                        return None;
                    }
                    let (u, v) = ((q - pa).cross(pc - pa) / det, (pb - pa).cross(q - pa) / det);
                    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]))
                });
                let (lo, hi) = zs.fold((f64::MAX, f64::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
                if lo <= hi { (lo, hi) } else { self.heights() }
            }
        }
    }

    /// Whether plan point `q` lies within its footprint.
    pub(crate) fn over(&self, q: P2) -> bool {
        match self {
            Solid::Box { frame, a, c, .. } => {
                let (s, t) = ((q - frame.o).dot(frame.u), (q - frame.o).dot(frame.n));
                (a.0..=a.1).contains(&s) && (c.0..=c.1).contains(&t)
            }
            Solid::Slab { face, .. } => geom::contains(&plan(face), q),
            Solid::Prism { ring, .. } => geom::contains(ring, q),
            Solid::Mesh { tris, .. } => tris.iter().any(|[a, b, c]| geom::contains(&[P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1])], q)),
        }
    }

    /// Its corners.
    pub(crate) fn corners(&self) -> Vec<P3> {
        let mut out = Vec::new();
        match self {
            Solid::Box { frame, a, c, z, .. } => {
                for (s, t, h) in [a.0, a.1].into_iter().flat_map(|s| [(s, c.0), (s, c.1)]).flat_map(|(s, t)| [(s, t, z.0), (s, t, z.1)]) {
                    let p = frame.o + frame.u * s + frame.n * t;
                    out.push([p.0, p.1, h]);
                }
            }
            Solid::Slab { face, rise, .. } => out.extend(face.iter().flat_map(|p| [*p, [p[0], p[1], p[2] + rise]])),
            Solid::Prism { ring, bottom, top, .. } => {
                out.extend(ring.iter().flat_map(|q| [[q.0, q.1, bottom.at(*q)], [q.0, q.1, top.at(*q)]]))
            }
            Solid::Mesh { tris, .. } => out.extend(tris.iter().flatten()),
        }
        out
    }

    /// The stretches of the line from `p` along unit `u` that lie over it, as distances from `p`.
    pub(crate) fn across(&self, p: P2, u: P2) -> Vec<(f64, f64)> {
        match self {
            Solid::Box { frame, a, c, .. } => {
                // Where the line lies between the box's sides, a pair of them at a time.
                let span = |axis: P2, (lo, hi): (f64, f64)| {
                    let (k0, k1) = ((p - frame.o).dot(axis), u.dot(axis));
                    if k1.abs() < 1e-12 {
                        return (lo..=hi).contains(&k0).then_some((f64::NEG_INFINITY, f64::INFINITY));
                    }
                    let (s0, s1) = ((lo - k0) / k1, (hi - k0) / k1);
                    Some((s0.min(s1), s0.max(s1)))
                };
                match (span(frame.u, *a), span(frame.n, *c)) {
                    (Some(x), Some(y)) if x.0.max(y.0) < x.1.min(y.1) => vec![(x.0.max(y.0), x.1.min(y.1))],
                    _ => Vec::new(),
                }
            }
            Solid::Slab { face, .. } => crossings(&plan(face), p, u),
            Solid::Prism { ring, .. } => crossings(ring, p, u),
            // Not as stretches of the line: one a section cuts, `cuts` slices; one it doesn't is shown beyond it.
            Solid::Mesh { .. } => Vec::new(),
        }
    }

    /// The rings a section along unit `u` from `p`, `len` long, cuts it into, as (along, up) in mm: where it lies over the
    /// line, level or along a sloped face; a convex mesh that `cut` allows is cut by the plane through the line, where its
    /// edges cross it (a tube across is its ring, an ellipse if it is oblique).
    pub(crate) fn cuts(&self, p: P2, u: P2, len: f64) -> Vec<Vec<P2>> {
        // A closed mesh, cut where it is: a form that isn't convex (a frame, a chair) as it is, a hole in it a hole.
        if let Solid::Mesh { tris, cut: true, .. } = self
            && let Some(rings) = slice(tris, p, u, len)
        {
            return rings;
        }
        if let Solid::Mesh { tris, cut: true, .. } = self {
            let side = |q: P3| (P2(q[0], q[1]) - p).dot(u.perp());
            let at = |q: P3| P2((P2(q[0], q[1]) - p).dot(u), q[2]);
            let mut pts = Vec::new();
            for [a, b, c] in tris {
                for (x, y) in [(a, b), (b, c), (c, a)] {
                    let (dx, dy) = (side(*x), side(*y));
                    if dx.abs() < 1e-9 {
                        pts.push(at(*x));
                    } else if dx * dy < 0.0 {
                        pts.push(at(*x) + (at(*y) - at(*x)) * (dx / (dx - dy)));
                    }
                }
            }
            let ring = geom::clip(&geom::clip(&geom::hull(pts), |q| q.0), |q| len - q.0);
            return if ring.len() >= 3 && geom::area(&ring) > 1e-6 { vec![ring] } else { Vec::new() };
        }
        self.across(p, u)
            .into_iter()
            .filter_map(|(a, b)| {
                let (a, b) = (a.max(0.0), b.min(len));
                // Level, or along a sloped face.
                let ((a0, a1), (b0, b1)) = (self.z_at(p + u * a), self.z_at(p + u * b));
                (b - a > 1e-6).then(|| vec![P2(a, a0), P2(b, b0), P2(b, b1), P2(a, a1)])
            })
            .collect()
    }

    pub(crate) fn tris(&self, out: &mut Vec<Tri>) {
        match self {
            Solid::Box { owner, color, tex, frame, a, c, z } => frame.cuboid(out, *owner, (*color, *tex), *a, *c, *z),
            Solid::Slab { owner, color, tex, face, rise } => prism(out, *owner, (*color, *tex), face, *rise),
            Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, vis } => {
                let (owner, color, tex, part, vis) = (*owner, *color, *tex, *part, *vis);
                // Counter-clockwise, so every face is turned out: a wall's ring runs the other way round.
                let turned: Vec<P2>;
                let ring = if geom::area(ring) < 0.0 {
                    turned = ring.iter().rev().copied().collect();
                    &turned
                } else {
                    ring
                };
                let at = |q: P2, p: &Plane| [q.0, q.1, p.at(q)];
                // A piece of a stair's smooth underside (a negative radius): its underside one surface with its
                // neighbours', and the sides it shares with them (bits of the centre's x) left out.
                let (under, inside) = match curve {
                    Some((c, r)) if *r < 0.0 => (Some((owner, usize::MAX)), c.0.max(0.0) as u32),
                    _ => (None, 0),
                };
                for [a, b, c] in geom::triangulate(ring) {
                    let pt = |i: usize| ring.get(i).copied().unwrap_or_default();
                    out.push(Tri {
                        p: [at(pt(a), top), at(pt(b), top), at(pt(c), top)],
                        owner,
                        color,
                        tex,
                        curve: None,
                        face: None,
                        vis,
                        part,
                    });
                    out.push(Tri {
                        p: [at(pt(a), bottom), at(pt(c), bottom), at(pt(b), bottom)],
                        owner,
                        color,
                        tex,
                        curve: under,
                        face: None,
                        vis,
                        part,
                    });
                }
                let curve = curve.filter(|(_, r)| *r >= 0.0);
                for (i, (a, b)) in geom::ring_edges(ring).enumerate() {
                    if i < 32 && inside & (1 << i) != 0 {
                        continue;
                    }
                    let (a0, b0, a1, b1) = (at(a, bottom), at(b, bottom), at(a, top), at(b, top));
                    // Along a curved wall's face (not across it, where it's cut), which face.
                    let curve = curve
                        .filter(|(c, _)| (b - a).unit().cross((a - *c).unit()).abs() > 0.5)
                        .map(|(c, r)| (owner, usize::from(((a + b) * 0.5).dist(c) > r)));
                    out.push(Tri { p: [a0, b0, b1], owner, color, tex, curve, face: None, vis, part });
                    out.push(Tri { p: [a0, b1, a1], owner, color, tex, curve, face: None, vis, part });
                }
            }
            // Each surface, and each flat face, keyed by its first triangle's place in `out`, which no other form's shares.
            // ponytail: worked out again for each component of a family; keep it per form if many big meshes slow a scene.
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, vis, part, .. } => {
                // A shared surface's key is past any triangle's place, so no other surface's is the same.
                let first = if *shared { usize::MAX - *caps } else { out.len() };
                let (surfaces, faces) = if *round {
                    ((0..tris.len()).map(|i| (i >= *caps).then_some(*caps)).collect(), vec![None; tris.len()])
                } else {
                    facets(tris)
                };
                for ((p, s), f) in tris.iter().zip(surfaces).zip(faces) {
                    out.push(Tri {
                        p: *p,
                        owner: *owner,
                        color: *color,
                        tex: *tex,
                        curve: s.map(|s| (*owner, first + s)),
                        face: f.map(|f| (first + f) as u32),
                        vis: *vis,
                        part: *part,
                    });
                }
            }
        }
    }
}

/// Where the upright plane through the line from `p` along unit `u` cuts closed mesh `tris`, `len` along it, as rings of
/// (along, up) in mm, each counter-clockwise: each loop the plane cuts the mesh's skin in, those inside one taken out of it
/// (a frame cut across its face is a ring round its opening). None where no loop closes, which only an open mesh
/// leaves: the caller then falls back on its hull.
pub(crate) fn slice(tris: &[[P3; 3]], p: P2, u: P2, len: f64) -> Option<Vec<Vec<P2>>> {
    // On the plane counts as in front of it, so a corner on it doesn't leave the loop through it twice.
    let side = |q: &P3| (P2(q[0], q[1]) - p).dot(u.perp());
    let at = |q: &P3| P2((P2(q[0], q[1]) - p).dot(u), q[2]);
    // Each point a crossing makes, by its place: a mesh whose edge is split on one side and not the other (as `csg` leaves
    // them) crosses the plane at the same place on both, so places, not edges, join the pieces into loops.
    const NEAR: f64 = 1e-3;
    let cell = |q: P2| ((q.0 / NEAR).floor() as i64, (q.1 / NEAR).floor() as i64);
    let mut points: Vec<P2> = Vec::new();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut point = |q: P2| -> usize {
        let (cx, cy) = cell(q);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(&i) = grid.get(&(cx + dx, cy + dy)).and_then(|v| v.iter().find(|&&i| points[i].dist(q) < NEAR)) {
                    return i;
                }
            }
        }
        points.push(q);
        grid.entry((cx, cy)).or_default().push(points.len() - 1);
        points.len() - 1
    };
    let mut segments: Vec<(usize, usize)> = Vec::new();
    for tri in tris {
        let s = tri.map(|q| side(&q));
        let crossed: Vec<usize> = (0..3)
            .filter_map(|i| {
                let (a, b, sa, sb) = (tri[i], tri[(i + 1) % 3], s[i], s[(i + 1) % 3]);
                ((sa >= 0.0) != (sb >= 0.0)).then(|| point(at(&a) + (at(&b) - at(&a)) * (sa / (sa - sb))))
            })
            .collect();
        if let [x, y] = crossed.as_slice()
            && x != y
        {
            segments.push((*x, *y));
        }
    }
    if segments.is_empty() {
        return Some(Vec::new());
    }
    // Each loop, walked from a piece not yet taken along those not yet taken; a walk that comes to an end before it comes
    // back is a hole in the skin, and left out.
    let mut by_point: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, (a, b)) in segments.iter().enumerate() {
        by_point.entry(*a).or_default().push(k);
        by_point.entry(*b).or_default().push(k);
    }
    let mut taken = vec![false; segments.len()];
    let mut loops: Vec<Vec<P2>> = Vec::new();
    let mut open = false;
    for first in 0..segments.len() {
        if taken[first] {
            continue;
        }
        taken[first] = true;
        let (from, mut here) = segments[first];
        let mut ring = vec![points[from]];
        let closed = loop {
            if here == from {
                break true;
            }
            ring.push(points[here]);
            let Some(&k) = by_point.get(&here).and_then(|ks| ks.iter().find(|&&k| !taken[k])) else { break false };
            taken[k] = true;
            let (a, b) = segments[k];
            here = if a == here { b } else { a };
        };
        if !closed {
            open = true;
            continue;
        }
        if ring.len() >= 3 && geom::area(&ring).abs() > 1e-6 {
            loops.push(if geom::area(&ring) < 0.0 { ring.into_iter().rev().collect() } else { ring });
        }
    }
    if open && loops.is_empty() {
        return None;
    }
    // How many loops hold each: an even count is solid, an odd one a hole in the loop just round it.
    let depth: Vec<usize> = loops
        .iter()
        .enumerate()
        .map(|(i, r)| loops.iter().enumerate().filter(|(j, o)| *j != i && geom::contains(o, r[0])).count())
        .collect();
    let mut out = Vec::new();
    for (i, outer) in loops.iter().enumerate().filter(|(i, _)| depth[*i].is_multiple_of(2)) {
        let holes = loops.iter().enumerate().filter(|(j, h)| depth[*j] == depth[i] + 1 && geom::contains(outer, h[0]));
        let pieces = holes.fold(vec![outer.clone()], |pieces, (_, h)| walls::minus(&pieces, h));
        for piece in pieces {
            let piece = geom::clip(&geom::clip(&piece, |q| q.0), |q| len - q.0);
            if piece.len() >= 3 && geom::area(&piece).abs() > 1e-6 {
                out.push(piece);
            }
        }
    }
    Some(out)
}

/// How far, in degrees, two triangles may turn at the edge they share and still be one surface:
/// the facets a curve is cut into turn less, a crease like a seat's rim more.
const SMOOTH: f64 = 20.0;

/// The curved surfaces and the flat faces a mesh's triangles make: those that share an edge and turn less than
/// [`SMOOTH`] degrees there are one. A surface with a bend in it is a curve, each triangle's as its first triangle's
/// index; one with none is a face, numbered the same way, so two faces in one plane that do not touch are two. None for a
/// triangle with no area, which has no plane to be one.
fn facets(tris: &[[P3; 3]]) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    /// The first triangle of `i`'s surface, as `up` links them, shortening the way as it goes.
    fn first(up: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = up.get(i)
            && p != i
        {
            let grand = up.get(p).copied().unwrap_or(p);
            if let Some(slot) = up.get_mut(i) {
                *slot = grand;
            }
            i = grand;
        }
        i
    }
    let limit = SMOOTH.to_radians().cos();
    let normals: Vec<P3> = tris.iter().map(|[a, b, c]| unit(cross(sub(*b, *a), sub(*c, *a)))).collect();
    let normal = |i: usize| normals.get(i).copied().unwrap_or_default();
    let mut up: Vec<usize> = (0..tris.len()).collect();
    // The first triangle on each side, whose corners a micron's grid names and [`welded`] joins to a twin in the cells
    // around it.
    // ponytail: a third triangle on a side meets only the first; pair them all if facet lines show.
    let mut edges: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
    let mut canon: HashMap<[i64; 3], [i64; 3]> = HashMap::new();
    let mut bent = Vec::new();
    for (i, t) in tris.iter().enumerate() {
        let mut corner = |k: usize| {
            let p = t.get(k % 3).copied().unwrap_or_default();
            welded(&mut canon, p.map(|x| (x * 1e3).round() as i64), p)
        };
        let corners = [corner(0), corner(1), corner(2)];
        for k in 0..3 {
            let (a, b) = (corners[k], corners[(k + 1) % 3]);
            let j = *edges.entry((a.min(b), a.max(b))).or_insert(i);
            // A triangle with no area has no normal, so it turns 90° from every other.
            let turn = dot(normal(i), normal(j));
            // One plane, whichever way round each triangle is wound, is one face; turning little the same way is one
            // surface. A fold (normals near opposite, so `turn` near -1) is neither.
            let flat = turn.abs() >= 1.0 - 1e-9;
            if j != i && a != b && (turn > limit || flat) {
                let (ri, rj) = (first(&mut up, i), first(&mut up, j));
                if let Some(slot) = up.get_mut(ri.max(rj)) {
                    *slot = ri.min(rj);
                }
                if !flat {
                    bent.push(i);
                }
            }
        }
    }
    let curved: HashSet<usize> = bent.into_iter().map(|i| first(&mut up, i)).collect();
    let mut curves = Vec::with_capacity(tris.len());
    let mut faces = Vec::with_capacity(tris.len());
    for (i, n) in normals.iter().enumerate() {
        let root = first(&mut up, i);
        let (curve, face) = if curved.contains(&root) { (Some(root), None) } else { (None, (dot(*n, *n) > 0.5).then_some(root)) };
        curves.push(curve);
        faces.push(face);
    }
    (curves, faces)
}

mod planes;
mod scene_ops;
mod solids_build;
#[allow(unused_imports)]
use planes::*;
#[allow(unused_imports)]
pub(crate) use planes::{Quick, QuickMap};
#[allow(unused_imports)]
use scene_ops::*;
#[allow(unused_imports)]
pub(crate) use scene_ops::{host_holes, level_slice, reaching_voids, top_solids};
#[allow(unused_imports)]
use solids_build::*;
#[allow(unused_imports)]
pub(crate) use solids_build::{
    Made, bounds_among, crossings, element_solids, extremes, lazy_points, lazy_solids, solids, solids_among_cancellable,
    solids_and_extremes, solids_and_extremes_cancellable, solids_and_extremes_deferred,
};

#[cfg(test)]
pub(crate) fn shaded(m: &Model) -> Vec<Solid> {
    solids(m).into_iter().flat_map(|s| layered(m, s)).collect()
}

fn layered(m: &Model, s: Solid) -> Vec<Solid> {
    layered_with(m, s).into_iter().map(|(s, _)| s).collect()
}

/// [`layered`], each piece with the place of its layer among its type's, none where it has no layers. A wall's layer carries its
/// function in its visibility bits ([`crate::family::visibility::with_layer`]): a view hiding Walls > Finish leaves it out. A
/// framing member is no layer's: Walls > Framing shows and hides it.
pub(crate) fn layered_with(m: &Model, s: Solid) -> Vec<(Solid, Option<usize>)> {
    let Some(Element::Wall(w)) = m.elements.get(s.owner()) else { return layers_of(m, s) };
    let layers = m.type_layers("wall", &w.type_name);
    let member = crate::family::visibility::framing(s.vis()) == Some(true);
    let mut out = layers_of(m, s);
    for (solid, k) in out.iter_mut().filter(|_| !member) {
        if let (Some(l), Solid::Mesh { vis, .. } | Solid::Prism { vis, .. }) = (k.and_then(|k| layers.get(k)), solid) {
            *vis = crate::family::visibility::with_layer(*vis, l.function);
        }
    }
    out
}

fn layers_of(m: &Model, s: Solid) -> Vec<(Solid, Option<usize>)> {
    let layers = match m.elements.get(s.owner()) {
        // A wall drawn in its imported shape is in that shape's materials already.
        Some(e) if e.imported().is_some() && crate::imported::live(m, s.owner()).is_some() => &[],
        Some(Element::Wall(w)) => m.type_layers("wall", &w.type_name),
        Some(Element::Floor(f)) => m.type_layers("floor", &f.type_name),
        Some(Element::Roof(r)) => m.type_layers("roof", &r.type_name),
        Some(Element::Ceiling(c)) => m.type_layers("ceiling", &c.type_name),
        _ => &[],
    };
    let total: f64 = layers.iter().map(|l| l.thickness).sum();
    if total <= 0.0 {
        return vec![(s, None)];
    }
    let colour = |l: &Layer, or: Rgb| m.materials.get(&l.material).map_or(or, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    // A framing member is in its own material, in the structure layer it stands in.
    if crate::family::visibility::framing(s.vis()) == Some(true) {
        let layer = match m.elements.get(s.owner()) {
            Some(Element::Wall(w)) => crate::framing::structure(m, w).map(|(k, _)| k),
            Some(Element::Floor(f)) => crate::framing::floor::structure(m, f).map(|(k, _)| k),
            Some(Element::Roof(r)) => crate::framing::roof::structure(m, r).map(|(k, _)| k),
            _ => None,
        };
        return vec![(s, layer)];
    }
    match s {
        Solid::Slab { owner, color, tex, face, rise } => {
            let mut out = Vec::new();
            let mut above = 0.0;
            for (k, l) in layers.iter().enumerate() {
                let r = rise * l.thickness / total;
                if r > 1e-9 {
                    let lift = rise - above - r;
                    let face = face.iter().map(|p| [p[0], p[1], p[2] + lift]).collect();
                    let slab = Solid::Slab { owner, color: colour(l, color), tex: over(skin(m, &l.material), tex), face, rise: r };
                    out.push((slab, Some(k)));
                }
                above += r;
            }
            out
        }
        // A shaped floor's or roof's over a level underside: from the top down, the layers above its variable one following
        // its top, those below it level over its underside, and the variable one between.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part, vis } if let Some(v) = m.variable_under(owner) => {
            let depth = top.z - bottom.z;
            let b = crate::model::Variable::bounds(Some(v), layers, depth);
            // Where layer `k` starts, from the top down: over the variable layer, under the top; under it, over the bottom.
            let at = |k: usize| {
                let from_top = b.get(k).copied().unwrap_or(depth);
                if k <= v.index { Plane { z: top.z - from_top, ..top } } else { Plane { z: bottom.z + (depth - from_top), ..bottom } }
            };
            layers
                .iter()
                .enumerate()
                .filter(|(_, l)| l.thickness > 1e-9 || l.variable)
                .map(|(k, l)| {
                    let prism = Solid::Prism {
                        owner,
                        color: colour(l, color),
                        tex: over(skin(m, &l.material), tex),
                        ring: ring.clone(),
                        bottom: at(k + 1),
                        top: at(k),
                        curve: None,
                        part,
                        vis,
                    };
                    (prism, Some(k))
                })
                .collect()
        }
        // A framed floor's piece, level, cut at its structure layer ([`framed_floor`]): each layer the part of it between the
        // heights that layer lies at.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part, vis }
            if bottom.g == P2(0.0, 0.0)
                && top.g == P2(0.0, 0.0)
                && let Some(Element::Floor(f)) = m.elements.get(owner)
                && m.floor_framing(f).is_some() =>
        {
            let z = crate::framing::floor::heights(m, f);
            layers
                .iter()
                .enumerate()
                .filter_map(|(k, l)| {
                    let (lo, hi) = (z.get(k + 1)?.max(bottom.z), z.get(k)?.min(top.z));
                    (hi - lo > 1e-6).then(|| {
                        let (bottom, top) = (Plane::flat(lo), Plane::flat(hi));
                        let (color, tex) = (colour(l, color), over(skin(m, &l.material), tex));
                        (Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part, vis }, Some(k))
                    })
                })
                .collect()
        }
        // A framed roof's piece, cut at its structure layer parallel to its slope ([`framed_roof`]): each layer the part of it
        // between the planes that layer lies between, found from the slab piece of the roof it lies over.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part, vis }
            if let Some(Element::Roof(r)) = m.elements.get(owner)
                && m.roof_framing(r).is_some()
                && let Some((under, rise)) = crate::framing::roof::under_at(m, r, geom::centroid(&ring), bottom.g) =>
        {
            let c = geom::centroid(&ring);
            let (b, t) = (bottom.at(c) - under.at(c), top.at(c) - under.at(c));
            let shares = crate::framing::roof::shares(m, r);
            layers
                .iter()
                .enumerate()
                .filter_map(|(k, l)| {
                    let (lo, hi) = (b.max(rise * shares.get(k + 1)?), t.min(rise * shares.get(k)?));
                    (hi - lo > 1e-6).then(|| {
                        let (bottom, top) = (Plane { z: under.z + lo, g: under.g }, Plane { z: under.z + hi, g: under.g });
                        let (color, tex) = (colour(l, color), over(skin(m, &l.material), tex));
                        (Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part, vis }, Some(k))
                    })
                })
                .collect()
        }
        // A wall's piece a door's or a window's voids cut, or a lofted wall's (slanted, or joined to a slanted one at an end):
        // each layer the part of it between two of the wall's boundaries, as a prism's are; a lofted wall's leaning with its
        // faces as it rises and run on past its ends, which move as it does ([`walls::slant::layer_slab`]). Should cutting
        // fail, the piece in one.
        Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }
            if matches!(m.elements.get(owner), Some(Element::Wall(_))) =>
        {
            let lofted = walls::slant::lofted(m, owner, None);
            let lines = if lofted { Vec::new() } else { walls::layer_lines(m, owner) };
            let (lo, hi) = tri_box(&tris);
            let mut meter = crate::csg::Meter::default();
            let mut out = Vec::new();
            for (k, l) in layers.iter().enumerate().filter(|(_, l)| l.thickness > 1e-9) {
                let slab: Vec<[P3; 3]> = if lofted {
                    let Some(slab) = walls::slant::layer_slab(m, owner, k, [lo, hi]) else { continue };
                    slab
                } else {
                    let (Some(a), Some(b)) = (lines.get(k), lines.get(k + 1)) else { continue };
                    let ring: Vec<P2> = a.iter().chain(b.iter().rev()).copied().collect();
                    if ring.len() < 3 || geom::area(&ring).abs() < 1e-6 {
                        continue;
                    }
                    let mut slab = Vec::new();
                    Solid::Prism {
                        owner,
                        color,
                        tex,
                        ring,
                        bottom: Plane::flat(lo[2] - 1.0),
                        top: Plane::flat(hi[2] + 1.0),
                        curve: None,
                        part: 0,
                        vis: 0,
                    }
                    .tris(&mut slab);
                    slab.into_iter().map(|t| t.p).collect()
                };
                let inside = crate::csg::subtract(&tris, &slab, &mut meter).and_then(|outside| {
                    if outside.is_empty() { Ok(tris.clone()) } else { crate::csg::subtract(&tris, &outside, &mut meter) }
                });
                let Ok(inside) = inside else {
                    return vec![(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }, None)];
                };
                if !inside.is_empty() {
                    let (color, tex) = (colour(l, color), over(skin(m, &l.material), tex));
                    let layer = Solid::Mesh { owner, color, tex, tris: inside, caps: 0, round: false, shared: false, cut, vis, part };
                    out.push((if shared { shared_faces(m, layer) } else { layer }, Some(k)));
                }
            }
            out
        }
        // A floor's, a ceiling's or a roof's piece the voids of what is on its faces cut: each layer the piece within that layer
        // of its uncut solids, in its material. Should cutting fail, the piece in one.
        Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }
            if let Some(e @ (Element::Floor(_) | Element::Ceiling(_) | Element::Roof(_))) = m.elements.get(owner) =>
        {
            let (lo, hi) = tri_box(&tris);
            let mut meter = crate::csg::Meter::default();
            let mut out = Vec::new();
            for (layer, place) in slab_solids(m, owner, e).into_iter().flat_map(|whole| layers_of(m, whole)) {
                let mut made = Vec::new();
                layer.tris(&mut made);
                let Some(first) = made.first() else { continue };
                let (layer_color, layer_tex) = (first.color, first.tex);
                let slab: Vec<[P3; 3]> = made.into_iter().map(|t| t.p).collect();
                let (a, b) = tri_box(&slab);
                if !(0..3).all(|c| a[c] < hi[c] && lo[c] < b[c]) {
                    continue;
                }
                let inside = crate::csg::subtract(&tris, &slab, &mut meter).and_then(|outside| {
                    if outside.is_empty() { Ok(tris.clone()) } else { crate::csg::subtract(&tris, &outside, &mut meter) }
                });
                let Ok(inside) = inside else {
                    return vec![(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }, None)];
                };
                if !inside.is_empty() {
                    out.push((
                        Solid::Mesh {
                            owner,
                            color: layer_color,
                            tex: layer_tex,
                            tris: inside,
                            caps: 0,
                            round: false,
                            shared: false,
                            cut,
                            vis,
                            part,
                        },
                        place,
                    ));
                }
            }
            out
        }
        // Across the wall from its exterior face in, each layer between two of its boundaries; the
        // outermost and innermost reach whatever lies past them.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve, part: tag, vis } => {
            let Some(w) = m.wall(owner) else {
                return vec![(Solid::Prism { owner, color, tex, ring, bottom, top, curve, part: tag, vis }, None)];
            };
            let (axis, b) = (Axis::of(w), walls::boundaries(m, w));
            let off = |q: P2| axis.project(q).1;
            let n = layers.len();
            layers
                .iter()
                .enumerate()
                .filter(|(_, l)| l.thickness > 1e-9)
                .filter_map(|(k, l)| {
                    let mut part = ring.clone();
                    if let Some(hi) = b.get(k).filter(|_| k > 0) {
                        part = geom::clip(&part, |q| hi - off(q));
                    }
                    if let Some(lo) = b.get(k + 1).filter(|_| k + 1 < n) {
                        part = geom::clip(&part, |q| off(q) - lo);
                    }
                    (part.len() >= 3 && geom::area(&part).abs() > 1e-6).then(|| {
                        let prism = Solid::Prism {
                            owner,
                            color: colour(l, color),
                            tex: over(skin(m, &l.material), tex),
                            ring: part,
                            bottom,
                            top,
                            curve,
                            part: tag,
                            vis,
                        };
                        (prism, Some(k))
                    })
                })
                .collect()
        }
        other => vec![(other, None)],
    }
}

/// Paint laid on the faces of elements: each triangle on a painted face takes the material it's painted, its colour and its
/// texture, in place of what its type is made of.
fn painted(m: &Model, tris: &mut [Tri], faces: &[&'static str]) {
    let owners: BTreeSet<Id> = tris.iter().map(|t| t.owner).collect();
    let paints: HashMap<Id, &serde_json::Map<String, serde_json::Value>> =
        owners.into_iter().filter_map(|id| Some((id, m.elements.get(id)?.params()?.get(paint::KEY)?.as_object()?))).collect();
    if paints.is_empty() {
        return;
    }
    for (t, face) in tris.iter_mut().zip(faces) {
        let Some(name) = paints.get(&t.owner).and_then(|p| p.get(*face)).and_then(|v| v.as_str()) else { continue };
        if let Some(x) = m.materials.get(name) {
            (t.color, t.tex) = (Rgb(x.color[0], x.color[1], x.color[2]), skin(m, name) | (t.tex & PART));
        }
    }
}

/// About how much memory a triangle of the 3D view takes, all told, where it is its element's own: the scene's (its points,
/// plane, normals and face), the card's vertices and picking, and what making them holds a while. A copy of a shape takes
/// [`BYTES_PER_COPIED_TRIANGLE`]. Measured on the annotated towers of 10 and 100 storeys (1.5 and 14.5 GB at the peak, the
/// model apart) with each class's triangles as [`triangles_of`] counts them.
pub const BYTES_PER_TRIANGLE: u64 = 500;

/// About how much a triangle of a component or a run whose type has others takes: a scene holds each copy of a shape once,
/// and the card draws it from its shape.
pub const BYTES_PER_COPIED_TRIANGLE: u64 = 120;

/// About how many triangles an element of each kind makes: a component (a family's copy) 114 and a run 96 on the tower, a
/// wall 161 (a framed one its members' too), the rest a dozen.
fn triangles_of(m: &Model, e: &Element) -> u64 {
    match e {
        Element::Component(_) => 120,
        // A framed wall's members are boxes of 12 triangles each, about 30 of them on a 4 m wall with a window.
        Element::Wall(w) if m.wall_framing(w).is_some() => 160 + 30 * 12,
        Element::Wall(_) => 160,
        e if e.run().is_some() => 100,
        Element::Rebar(_) => 100,
        _ => 12,
    }
}

/// About how many bytes a 3D view of the whole of `m` takes ([`BYTES_PER_TRIANGLE`]; a component or a run whose type others
/// have too [`BYTES_PER_COPIED_TRIANGLE`], as copies of one shape are held once). A 3D view always holds every element: this
/// is what it tells the user it needs, never a reason to leave any out.
pub fn estimate(m: &Model) -> u64 {
    // What a component or a run is a copy of, as near as its element says.
    fn kind(e: &Element) -> Option<(&str, &str)> {
        match e {
            Element::Component(c) => Some((c.family.as_str(), c.type_name.as_str())),
            e => e.run().map(|r| ("", r.type_name.as_str())),
        }
    }
    let mut kinds: HashMap<(&str, &str), u32> = HashMap::new();
    for e in m.elements.values() {
        if let Some(k) = kind(e) {
            *kinds.entry(k).or_default() += 1;
        }
    }
    m.elements
        .values()
        .map(|e| {
            let copied = kind(e).and_then(|k| kinds.get(&k)).is_some_and(|n| *n > 1);
            triangles_of(m, e).saturating_mul(if copied { BYTES_PER_COPIED_TRIANGLE } else { BYTES_PER_TRIANGLE })
        })
        .fold(0u64, u64::saturating_add)
}

/// The names a triangle's face has, as paint names them; a scene holds each triangle's as its place here.
const FACE_NAMES: [&str; 6] = ["", "exterior", "interior", "top", "bottom", "all"];

/// Each triangle's face, as paint names them (`exterior`, `interior`, `top`, `bottom`, `all`, or none), a byte each.
#[derive(Clone, Debug, Default, PartialEq)]
struct Faces(Vec<u8>);

impl Faces {
    /// Triangle `i`'s face, `""` where it has none.
    fn get(&self, i: usize) -> Option<&'static str> {
        self.0.get(i).map(|k| FACE_NAMES.get(usize::from(*k)).copied().unwrap_or(""))
    }

    /// Triangle `i`'s face as it is held: its place in [`FACE_NAMES`].
    fn code(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }

    /// The faces of `range`, as they are held.
    fn codes(&self, range: std::ops::Range<usize>) -> Option<&[u8]> {
        self.0.get(range)
    }

    fn extend_codes(&mut self, codes: &[u8]) {
        self.0.extend_from_slice(codes);
    }
}

impl Extend<&'static str> for Faces {
    fn extend<I: IntoIterator<Item = &'static str>>(&mut self, names: I) {
        self.0.extend(names.into_iter().map(|f| FACE_NAMES.iter().position(|n| *n == f).and_then(|k| u8::try_from(k).ok()).unwrap_or(0)));
    }
}

impl FromIterator<&'static str> for Faces {
    fn from_iter<I: IntoIterator<Item = &'static str>>(names: I) -> Faces {
        let mut out = Faces::default();
        out.extend(names);
        out
    }
}

/// A plane's number, as a triangle holds it.
fn plane_number(k: usize) -> u32 {
    u32::try_from(k).unwrap_or(u32::MAX)
}

/// A scene being made, an element at a time ([`Scene::new_among_cancellable`]).
struct Making {
    tris: tris::Tris,
    planes: Vec<u32>,
    smooth: Vec<Option<Arc<[P3; 3]>>>,
    faces: Faces,
    shared: tris::Shared,
    placements: Vec<(usize, crate::component_geometry::ComponentInstance)>,
    spans: Vec<Span>,
    skins: Vec<Option<Sampler>>,
    table: PlaneTable,
    keys: HashMap<ShapeKey, usize>,
    shapes: Vec<Vec<[P3; 3]>>,
}

impl Making {
    /// Its lists held at their lengths, the scene made: grown an element at a time, a list keeps up to as much again spare.
    fn shrink_to_fit(&mut self) {
        self.tris.shrink_to_fit();
        self.planes.shrink_to_fit();
        self.smooth.shrink_to_fit();
        self.faces.0.shrink_to_fit();
        self.placements.shrink_to_fit();
        self.spans.shrink_to_fit();
    }

    /// An element's triangles made [`ready`], put after those put before: their textures found, their planes numbered and
    /// their corner normals shared as the whole scene's are, and each copy of a shape among them held once. What it does
    /// depends on what was put before, so elements are put one at a time, in their order.
    fn one(&mut self, m: &Model, ready: Ready) {
        let Ready { id, tris: own, faces, normals, bounds, textures } = ready;
        skins_of(m, &mut self.skins, &textures);
        tris::room_for(&mut self.planes, own.len());
        tris::room_for(&mut self.smooth, own.len());
        tris::room_for(&mut self.faces.0, own.len());
        self.planes.extend(own.iter().map(|t| plane_number(self.table.assign(t))));
        let shared = &mut self.shared;
        self.smooth.extend(normals.into_iter().map(|n| shared.normal_values(n)));
        self.faces.extend_codes(&faces);
        let start = self.tris.len();
        let copies = m.elements.get(id).map(|e| update::copies_in(m, id, e, &own, &mut self.keys, &mut self.shapes)).unwrap_or_default();
        let len = own.len();
        self.tris.extend_from(&tris::Tris::compact(own, &copies, &self.shapes, &mut self.shared), 0..len);
        self.placements.extend(copies.into_iter().map(|(first, copy)| (start + first, copy)));
        self.spans.push(Span { id, at: start..start + len, bounds });
    }
}

/// An element's triangles as far as they are its own business, made on any thread: their surfaces numbered in the element,
/// their faces named and painted, their corner normals found and the box round them.
struct Ready {
    id: Id,
    tris: Vec<Tri>,
    /// Each triangle's face, as [`Faces`] holds it.
    faces: Vec<u8>,
    normals: Vec<Option<[P3; 3]>>,
    bounds: [P3; 2],
    textures: BTreeSet<u32>,
}

/// [`Ready`] of an element's triangles `own`, whose owner is `id`.
fn ready(m: &Model, rules: &HashMap<Id, Rule>, id: Id, mut own: Vec<Tri>) -> Ready {
    local_surfaces(&mut own);
    let faces: Vec<&'static str> = own.iter().map(|t| rules.get(&t.owner).map_or("", |r| r.face(&t.p))).collect();
    painted(m, &mut own, &faces);
    let normals = corner_normal_values(&own);
    let bounds = bounds(own.iter().flat_map(|t| t.p)).unwrap_or_default();
    let textures = textures(&own);
    Ready { id, tris: own, faces: Faces::from_iter(faces).0, normals, bounds, textures }
}

/// The elements of `solids`, each [`ready`], in their order: one element's triangles are those of its solids that come one
/// after another, and an element whose solids come in two runs is put twice, as it always was.
fn ready_all(m: &Model, solids: Vec<Solid>) -> Vec<Ready> {
    let rules = rules_of(m, solids.iter().map(Solid::owner));
    let mut out = Vec::new();
    let mut element: Vec<Tri> = Vec::new();
    let put = |tris: Vec<Tri>, out: &mut Vec<Ready>| {
        let mut tris = tris;
        while !tris.is_empty() {
            let owner = tris.first().map_or(0, |t| t.owner);
            let n = tris.iter().take_while(|t| t.owner == owner).count();
            let rest = tris.split_off(n);
            out.push(ready(m, &rules, owner, tris));
            tris = rest;
        }
    };
    for solid in solids.into_iter().flat_map(|s| layered(m, s)) {
        if element.first().is_some_and(|t| t.owner != solid.owner()) {
            put(std::mem::take(&mut element), &mut out);
        }
        solid.tris(&mut element);
    }
    put(element, &mut out);
    out
}

/// `solids` in runs of about `n` elements each, cut only where one element's solids end and another's begin.
fn by_elements(solids: Vec<Solid>, n: usize) -> Vec<Vec<Solid>> {
    let (mut out, mut run, mut owners) = (Vec::new(), Vec::new(), 0);
    for s in solids {
        if run.last().is_some_and(|l: &Solid| l.owner() != s.owner()) {
            owners += 1;
            if owners >= n {
                out.push(std::mem::take(&mut run));
                owners = 0;
            }
        }
        run.push(s);
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// The model as triangles, each with its plane, and its corner normals where it's a curve's: what
/// every picture of it is drawn from.
pub struct Scene {
    tris: tris::Tris,
    planes: Vec<u32>,
    smooth: Vec<Option<Arc<[P3; 3]>>>,
    faces: Arc<Faces>,
    /// What equal copies and curves share, held once, so an edit's are shared with the rest.
    shared: tris::Shared,
    /// Each texture the scene uses, by id. A textured triangle lies across its plane as [`basis`] says.
    skins: Vec<Option<Sampler>>,
    /// Each element's pattern frame — where its top's model pattern starts and how far it is turned, degrees
    /// counter-clockwise — so the texture a ground shows in 3D turns with the pattern a plan draws.
    frames: BTreeMap<Id, [f64; 3]>,
    /// The edges a wireframe draws, found when one is first asked for.
    edges: OnceLock<Vec<(usize, [P3; 2])>>,
    /// Its triangles in a hierarchy of boxes, in runs, made when a pick first asks ([`screen`]): what is near a pixel.
    near: OnceLock<screen::Near>,
    /// The masses, which a section's picture leaves out: it outlines where its line cuts them.
    masses: BTreeSet<Id>,
    /// Each level's plane: its name, and the corners of its extent at its elevation.
    levels: Vec<(Id, String, [P3; 4])>,
    /// The scans point clouds place, drawn as dots over the surfaces.
    scans: Vec<Scan>,
    /// The components whose triangles are a shape of [`Scene::shapes`] placed, exactly: where in `tris` the copy starts, and
    /// how it is placed. A card draws each shape once and places it for each copy.
    placements: Vec<(usize, crate::component_geometry::ComponentInstance)>,
    /// Each component shape's triangles in its family's own axes, in the order a copy's are in `tris`.
    shapes: Vec<Vec<[P3; 3]>>,
    /// What each shape is the shape of, so a copy an edit makes finds its own.
    shape_keys: HashMap<ShapeKey, usize>,
    /// Each element's run of triangles and the box round them, in the elements' order: what an edit replaces.
    spans: Vec<Span>,
    /// What numbered the planes, so an edit numbers its triangles' among them.
    table: PlaneTable,
}

/// An element's triangles in a scene: where they are in its `tris`, and the box round them.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    id: Id,
    at: std::ops::Range<usize>,
    bounds: [P3; 2],
}

/// What a shape of a scene is the shape of: a family's type, mirrored or not, with the values its family evaluates; or the
/// tube the round runs of a material are.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ShapeKey {
    Family(crate::component_geometry::Key),
    Tube(String),
    /// A curtain wall's box part: its material, and its size to the last bit.
    Part(String, [u64; 3]),
}

/// Each element's run of `tris`, in their order: an element's triangles are made together.
fn spans_of(tris: impl IntoIterator<Item = Tri>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    // The span being found: its first triangle's place, owner and the box so far.
    let mut open: Option<(usize, Id, [P3; 2])> = None;
    let mut i = 0;
    for t in tris {
        match &mut open {
            Some((_, owner, b)) if *owner == t.owner => {
                for q in t.p {
                    *b = [std::array::from_fn(|k| b[0][k].min(q[k])), std::array::from_fn(|k| b[1][k].max(q[k]))];
                }
            }
            _ => {
                if let Some((at, id, bounds)) = open.take() {
                    out.push(Span { id, at: at..i, bounds });
                }
                open = Some((i, t.owner, bounds(t.p.into_iter()).unwrap_or_default()));
            }
        }
        i += 1;
    }
    if let Some((at, id, bounds)) = open {
        out.push(Span { id, at: at..i, bounds });
    }
    out
}

/// A triangle of the scene as a file takes it ([`Scene::facets`]).
pub(crate) struct Facet {
    pub owner: Id,
    pub corners: [P3; 3],
    /// Unit, at the corners: the curve's where the triangle is on a curved surface, else its own, turned out as its corners wind.
    /// All zero for a triangle with no area.
    pub normals: [P3; 3],
    /// As the view shades it.
    pub color: Rgb,
    /// How see-through, percent: as much as its material, or the view makes it.
    pub clearness: u8,
}

/// A scan as a point cloud places it: its points and colours (shared with the model's), and where they go.
struct Scan {
    owner: Id,
    points: Arc<Vec<[f32; 3]>>,
    colours: Option<Arc<Vec<[u8; 3]>>>,
    /// Its middle in the model, and the cosine and sine of its turn.
    at: P3,
    turn: (f64, f64),
    /// The corners of the box round its points in the model, for fitting the view to it.
    corners: [P3; 8],
}

impl Scan {
    fn place(&self, p: [f32; 3]) -> P3 {
        let (x, y, (cos, sin)) = (f64::from(p[0]), f64::from(p[1]), self.turn);
        [self.at[0] + x * cos - y * sin, self.at[1] + x * sin + y * cos, self.at[2] + f64::from(p[2])]
    }
}

impl Scan {
    /// Point `i`'s colour: its own, or the grey of one with none; the view's, unless it gives none.
    fn colour(&self, i: usize, plain: bool, look: &Look) -> Rgb {
        let grey = Rgb(crate::cloud::GREY, crate::cloud::GREY, crate::cloud::GREY);
        let base = self.colours.as_ref().and_then(|c| c.get(i)).map_or(grey, |c| Rgb(c[0], c[1], c[2]));
        if plain { base } else { look.surface(self.owner, base) }
    }
}

/// The first pixel of the dot a point seen at `(x, y, z)` draws, [`DOT`] pixels each way from it, in a picture of `(w, h)`; none
/// where none of it is in the picture.
fn dot_at((x, y, z): (f64, f64, f64), (w, h): (usize, usize)) -> Option<(i64, i64)> {
    let half = DOT as f64 / 2.0;
    let (x0, y0) = ((x - half).round(), (y - half).round());
    (x0 > -(DOT as f64) && y0 > -(DOT as f64) && x0 < w as f64 && y0 < h as f64 && z.is_finite()).then_some((x0 as i64, y0 as i64))
}

/// Whether all that changed from `before` to `after` is the section box of the default 3D view: then its scene and its mesh are
/// as they were, a box being asked of them when they are drawn and picked.
pub fn differs_only_in_section_box(before: &Model, after: &Model) -> bool {
    let crate::ids::Changed::Ids(changed) = after.changed_since(before) else { return false };
    let views = [before.default_3d(), after.default_3d()];
    changed.iter().all(|id| views.contains(&Some(*id)))
        && Look::of_3d(before).with_section_box(None) == Look::of_3d(after).with_section_box(None)
}

/// Whether the 3D view draws `after` from the scene and the mesh it made of `before`: what changed is only what neither reads
/// (3D views and the dimensions in them: a camera view's eye and target written back as the hand lets it be, a camera view
/// made, a 3D dimension placed), and the default 3D view looks as it did but for its section box, which a picture asks of
/// them as it is drawn.
pub fn scene_kept(before: &Model, after: &Model) -> bool {
    scene_kept_in(before, after, None)
}

/// [`scene_kept`] for the 3D view `view` (a camera view, or the default one when none): what changed is only what neither its
/// scene nor its mesh reads, and that view looks as it did but for its section box.
pub fn scene_kept_in(before: &Model, after: &Model, view: Option<Id>) -> bool {
    let crate::ids::Changed::Ids(changed) = after.changed_since(before) else { return false };
    let unseen = |m: &Model, id: Id| m.elements.get(id).is_none_or(|e| matches!(e, Element::View3D(_) | Element::Dimension3D(_)));
    changed.iter().all(|id| unseen(before, *id) && unseen(after, *id))
        && Look::of_3d_view(before, view).with_section_box(None) == Look::of_3d_view(after, view).with_section_box(None)
}

/// The most points a picture draws, as Revit's density does: past it, every so many of each scan's.
pub const DRAWN: usize = 2_000_000;

/// How wide a point is drawn, px.
pub(crate) const DOT: usize = 2;

/// Which of `total` points a picture draws: every one of so many.
pub(crate) fn every(total: usize) -> usize {
    total.div_ceil(DRAWN).max(1)
}

/// How an element's triangles name their faces.
enum Rule {
    /// A wall's: its exterior is to the left of its start to its end.
    Wall(Axis),
    /// A floor's, a roof's or a ceiling's: facing up or down.
    Slab,
    /// Any other: all of it is one face.
    Whole,
}

impl Rule {
    /// The face a triangle is on, or none where it's on no face that can be painted (a wall's top or end).
    fn face(&self, p: &[P3; 3]) -> &'static str {
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        match self {
            Rule::Wall(axis) => {
                let c = P2((p[0][0] + p[1][0] + p[2][0]) / 3.0, (p[0][1] + p[1][1] + p[2][1]) / 3.0);
                crate::hosting::wall_side(n, axis.tangent(axis.project(c).0).perp()).map_or("", |f| f.name())
            }
            Rule::Slab => crate::hosting::slab_side(n).map_or("", |f| f.name()),
            Rule::Whole => "all",
        }
    }
}

/// The normal's height over a face that a paving's pattern is projected in plan over: more up than this, the pattern
/// lies in plan and runs over the whole graded surface, cut only where the ground folds steeply under it.
const PAVED: f64 = 0.5;

/// Each element's pattern frame: where its top's model pattern starts in plan, and how far it is turned, degrees
/// counter-clockwise — the frame `fill_pattern` draws it in, so a ground's texture turns with it.
fn pattern_frames(m: &Model) -> BTreeMap<Id, [f64; 3]> {
    let frame = |origin: P2, angle: f64| [origin.0, origin.1, angle];
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Floor(f) => Some((*id, frame(f.pattern_origin, f.pattern_angle))),
            Element::Toposolid(t) => Some((*id, frame(t.pattern_origin, t.pattern_angle))),
            _ => None,
        })
        .collect()
}

/// Two unit vectors across a triangle's plane, the way a texture's across and up lie on it, and the triangle's normal. A
/// face that lies flat, or gently enough (a ground's), takes the plan's own: east and north, so one paving runs unbroken
/// across a fold, as the pattern a plan draws does. Any steeper face, a wall's or a pitch past [`PAVED`], has across level
/// (to the right of someone looking at it) and up going up it.
fn basis(t: &Tri, turn: f64) -> [P3; 3] {
    let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
    if n[2] > PAVED {
        // The plan's axes, turned by the element's pattern angle: degrees counter-clockwise, as `fill_pattern` draws it.
        let (s, c) = turn.to_radians().sin_cos();
        return [[c, s, 0.0], [-s, c, 0.0], n];
    }
    let level = cross([0.0, 0.0, 1.0], n);
    let across = if dot(level, level) < 1e-4 { [1.0, 0.0, 0.0] } else { unit(level) };
    [across, unit(cross(n, across)), n]
}

/// Whether `p` is inside `look`'s section box, or there is none.
fn kept(look: &Look, p: P3) -> bool {
    look.section_box().is_none_or(|(lo, hi)| (0..3).all(|k| p[k] >= lo[k] - TOL && p[k] <= hi[k] + TOL))
}

/// A face of the model under a pixel ([`Scene::face_at`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub at: P3,
    pub normal: P3,
    pub owner: Id,
    pub tris: Vec<[P3; 3]>,
}

/// Where a level's name goes in a 3D view: a vertical plane, unseen, past the right end of its
/// plane's far edges and in line with the one that ends there, lettered with the name. It is where an
/// elevation marker (an annotation family, later) will stand.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelHead {
    pub level: Id,
    pub name: String,
    /// Along its foot, then up its far side: on the level's elevation, and its lettering's height above.
    pub corners: [P3; 4],
}

/// How tall a level's name is lettered in 3D, px; and the room round it.
const HEAD_TEXT: f32 = 11.0;
const HEAD_PAD: f32 = 3.0;

/// The rows of pixels a job of the software picture draws.
const RASTER_ROWS: usize = 32;

/// A triangle as the software picture projects it.
struct Projected {
    id: u32,
    p: [(f64, f64, f64); 3],
    area: f64,
    x: (usize, usize),
    y: (usize, usize),
    corners: Option<[f64; 3]>,
}

impl Scene {
    /// The box each of `ids` takes in the scene, from its triangles: another person's selection, outlined in a Co-Work session's
    /// 3D view. An element the scene doesn't draw has none.
    /// The box round every triangle of the scene: what the 3D view draws its work plane over, without making the model's solids
    /// again ([`Model::model_box`]). None for a scene of nothing.
    pub fn bounds(&self) -> Option<(P3, P3)> {
        let mut spans = self.spans.iter().map(|s| s.bounds);
        let first = spans.next()?;
        Some(spans.fold((first[0], first[1]), |(lo, hi), [a, b]| {
            (std::array::from_fn(|i| lo[i].min(a[i])), std::array::from_fn(|i| hi[i].max(b[i])))
        }))
    }

    pub fn boxes(&self, ids: &HashSet<Id>) -> BTreeMap<Id, (P3, P3)> {
        let mut out: BTreeMap<Id, (P3, P3)> = BTreeMap::new();
        if ids.is_empty() {
            return out;
        }
        for t in self.tris.iter().filter(|t| ids.contains(&t.owner)) {
            let (lo, hi) = out.entry(t.owner).or_insert(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
            for p in &t.p {
                for i in 0..3 {
                    (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]));
                }
            }
        }
        out
    }

    pub fn new(m: &Model) -> Scene {
        Self::new_cancellable(m, &|| false).unwrap_or_else(|| Scene {
            tris: Vec::new().into(),
            planes: Vec::new(),
            smooth: Vec::new(),
            faces: Arc::default(),
            shared: tris::Shared::default(),
            skins: Vec::new(),
            frames: BTreeMap::new(),
            masses: BTreeSet::new(),
            levels: Vec::new(),
            scans: Vec::new(),
            edges: OnceLock::new(),
            near: OnceLock::new(),
            placements: Vec::new(),
            shapes: Vec::new(),
            shape_keys: HashMap::new(),
            spans: Vec::new(),
            table: PlaneTable::default(),
        })
    }

    /// Build a view snapshot, releasing superseded work between its expensive stages.
    pub fn new_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        Scene::new_among_cancellable(m, None, cancelled)
    }

    /// The scene of the elements `among` names (none: every one), each as the whole scene has it: what a 3D view of a model too
    /// big for the memory there is holds ([`stream`]).
    pub fn new_among_cancellable(m: &Model, among: Option<&BTreeSet<Id>>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        Self::new_among_on(m, among, cancelled, render_pool())
    }

    /// [`Scene::new_among_cancellable`], each batch's triangles made on `pool`'s threads, or on this one: the same scene, to
    /// the bit, either way.
    fn new_among_on(
        m: &Model,
        among: Option<&BTreeSet<Id>>,
        cancelled: &(dyn Fn() -> bool + Sync),
        pool: Option<&rayon::ThreadPool>,
    ) -> Option<Scene> {
        if cancelled() {
            return None;
        }
        let mut made = Making {
            tris: tris::Tris::default(),
            planes: Vec::new(),
            smooth: Vec::new(),
            faces: Faces::default(),
            shared: tris::Shared::default(),
            placements: Vec::new(),
            spans: Vec::new(),
            skins: vec![None; m.materials.len() + 1],
            table: PlaneTable::default(),
            keys: HashMap::new(),
            shapes: Vec::new(),
        };
        // A batch at a time, its elements' triangles made, their faces named and painted, on every core; then put in their
        // order on this one, their planes numbered and each copy of a shape among them held once. The whole scene's triangles,
        // and its solids, are never all made at once.
        // The last element of a batch waits for the next, which may go on with it; and a batch's elements are put while the next
        // batch's are made ready.
        let mut carried: Vec<Solid> = Vec::new();
        let mut waiting: Vec<Vec<Ready>> = Vec::new();
        let make = |solids: Vec<Solid>| -> Vec<Vec<Ready>> {
            let runs = by_elements(solids, 128);
            match pool {
                Some(pool) if runs.len() > 1 => {
                    use rayon::prelude::*;
                    pool.install(|| runs.into_par_iter().map(|run| ready_all(m, run)).collect())
                }
                _ => runs.into_iter().map(|run| ready_all(m, run)).collect(),
            }
        };
        let put = |made: &mut Making, ready: Vec<Vec<Ready>>| {
            for r in ready.into_iter().flatten() {
                made.one(m, r);
            }
        };
        solids_by_batch(m, among, cancelled, |batch| {
            let mut solids = std::mem::take(&mut carried);
            solids.extend(batch);
            let last = solids.last().map(Solid::owner);
            let cut = solids.iter().rposition(|s| Some(s.owner()) != last).map_or(0, |k| k + 1);
            carried = solids.split_off(cut);
            if cancelled() {
                return;
            }
            let before = std::mem::take(&mut waiting);
            waiting = match pool {
                Some(pool) => pool.install(|| rayon::join(|| put(&mut made, before), || make(solids)).1),
                None => {
                    put(&mut made, before);
                    make(solids)
                }
            };
        })?;
        if cancelled() {
            return None;
        }
        put(&mut made, waiting);
        put(&mut made, make(carried));
        made.shrink_to_fit();
        if cancelled() {
            return None;
        }
        let (masses, levels, scans) = whole_model(m, &made.spans);
        Some(Scene {
            tris: made.tris,
            planes: made.planes,
            smooth: made.smooth,
            faces: Arc::new(made.faces),
            shared: made.shared,
            skins: made.skins,
            frames: pattern_frames(m),
            masses,
            levels,
            scans,
            edges: OnceLock::new(),
            near: OnceLock::new(),
            placements: made.placements,
            shapes: made.shapes,
            shape_keys: made.keys,
            spans: made.spans,
            table: made.table,
        })
    }

    /// The scene a section's or an elevation's picture through `cam` and `clip` is drawn from, of what `look` shows: only
    /// what can show in it, each element whole. Its picture is hidden line, so the scene holds the triangles, their faces and
    /// their planes, not the textures and smooth normals a shaded view needs. What it leaves out:
    /// - what lies outside the picture, before the line (cut away) or past the far clip;
    /// - what lies strictly behind what hides it: walls, floors, roofs, ceilings, doors, windows and columns are drawn into
    ///   a depth buffer first (as the picture draws them, clipped as it is), kept as tiles of their farthest depth, and an
    ///   element whose box is nearer than none of the tiles it covers can win no pixel of the picture.
    ///
    /// Every pixel of its picture is what the whole scene's is: what is left out was behind, and the rest are drawn in the
    /// order they are in the whole scene.
    pub(crate) fn section(m: &Model, work: Work<'_>, cam: &Camera, clip: &Clip, look: &Look) -> Scene {
        Self::section_cancellable(m, work, cam, clip, look, &|| false).unwrap_or_else(|| Self::bare(Vec::new()))
    }

    pub(crate) fn section_cancellable(
        m: &Model,
        work: Work<'_>,
        cam: &Camera,
        clip: &Clip,
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Scene> {
        let tris = Self::section_tris(m, work, (cam, clip, look), None, cancelled)?;
        Self::section_of(m, tris, cancelled)
    }

    /// The triangles of [`Scene::section`]'s scene, in the order of their elements; with `again`, made from those of the scene
    /// of the same picture before an edit and where on the screen the edit is (each box of what it made again, before and
    /// after; [`SectionAgain`]): what may show there made again, and every other element's triangles kept. What showed
    /// nowhere there shows as it did, and the rest, whatever it is, is drawn into the depths as the whole scene draws it: each
    /// pixel is the whole scene's.
    pub(crate) fn section_tris(
        m: &Model,
        (solids, ranges, placed, boxes): Work<'_>,
        (cam, clip, look): (&Camera, &Clip, &Look),
        again: Option<SectionAgain<'_>>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<Tri>> {
        if cancelled() {
            return None;
        }
        // An element's box, round the points that may be its farthest, and where its solids are; a component's are made only
        // if it shows. None for what the look doesn't show, or a mass.
        let boxed = |id: Id, b: &Option<[P3; 2]>| -> Option<Boxed3> {
            let e = m.elements.get(id);
            (look.shows(id) && !matches!(e, Some(Element::Mass(_)))).then(|| {
                let at = match e {
                    Some(Element::Component(_)) => 0..0,
                    _ => ranges.get(&id).cloned().unwrap_or(0..0),
                };
                (id, *b, at)
            })
        };
        let own = |id: Id, at: &std::ops::Range<usize>| solids.painted(at.clone()).filter(move |s| s.owner() == id && s.seen_in(look));
        let (w, h) = (cam.width.clamp(1, MAX_SIDE) as usize, cam.height.clamp(1, MAX_SIDE) as usize);
        let project = cam.projector();
        // An element's triangles as the scene makes them.
        let make = |(id, _, at): &Boxed3, components: &mut crate::component_geometry::Components, tris: &mut Vec<Tri>| {
            let made: Vec<Solid> = match m.elements.get(*id) {
                Some(e @ Element::Component(_)) => lazy_solids(m, *id, e, components),
                // No solids in the list: a round run left until now, or one that has none, which makes none here.
                Some(e) if at.is_empty() && e.run().is_some() => lazy_solids(m, *id, e, components),
                _ => own(*id, at).collect(),
            };
            for solid in made.into_iter().flat_map(|s| layered(m, s)) {
                solid.tris(tris);
            }
        };
        if let Some(again) = again {
            // Only those that may lie where the edit is on the screen.
            let near: Vec<Boxed3> = again
                .candidates
                .iter()
                .filter_map(|id| {
                    let at = placed.binary_search_by_key(id, |(id, _)| *id).ok()?;
                    boxed(*id, boxes.get(at)?)
                })
                .collect();
            let screens: Vec<Option<[f64; 6]>> = near.iter().map(|(_, b, _)| b.as_ref().and_then(|b| Tiles::screen(&project, b))).collect();
            return again.tris(m, (&near, &screens), (w, h), (clip, &project), &make, cancelled);
        }
        // Each element's box, and where its solids are.
        let listed: Vec<_> = placed.iter().zip(boxes).collect();
        let boxes: Vec<Boxed3> = in_order(&listed, |((id, _), b)| boxed(*id, b)).into_iter().flatten().collect();
        // The occluders drawn, as the picture draws them.
        let hides = |id: Id| {
            matches!(
                m.elements.get(id),
                Some(
                    Element::Wall(_)
                        | Element::Floor(_)
                        | Element::Roof(_)
                        | Element::Ceiling(_)
                        | Element::Door(_)
                        | Element::Window(_)
                        | Element::Column(_)
                        | Element::StructuralColumn(_)
                )
            )
        };
        // Each box on the screen, once.
        let screens: Vec<Option<[f64; 6]>> = in_order(&boxes, |(_, b, _)| b.as_ref().and_then(|b| Tiles::screen(&project, b)));
        // The occluders nearest first, drawn in batches each twice the last; before each, those already behind what is
        // drawn are left out: behind part of the depths, they are behind all of them, and the nearest at every pixel is
        // what it would be with them.
        let mut tiles = Tiles::of(vec![f32::NEG_INFINITY; w * h], w, h);
        let nearest = |i: &usize| screens.get(*i).copied().flatten().map_or(f64::INFINITY, |s| s[5]);
        let mut pending: Vec<usize> =
            in_order(&boxes, |(id, ..)| hides(*id)).into_iter().enumerate().filter_map(|(i, hiding)| hiding.then_some(i)).collect();
        pending.sort_by(|a, b| nearest(b).total_cmp(&nearest(a)).then(a.cmp(b)));
        let (mut batch, mut hit, mut lit) = (256, vec![u32::MAX; w * h], vec![0.0; w * h]);
        while !pending.is_empty() {
            if cancelled() {
                return None;
            }
            let rest = pending.split_off(batch.min(pending.len()));
            let groups: Vec<&[usize]> = pending.chunks(TRIS_AT_ONCE).collect();
            let made = in_order(&groups, |group| {
                let mut tris = Vec::new();
                for &i in *group {
                    if cancelled() {
                        return None;
                    }
                    let Some((id, _, at)) = boxes.get(i) else { continue };
                    if tiles.may_show_on(clip, screens.get(i).and_then(Option::as_ref)) {
                        for solid in own(*id, at).flat_map(|s| layered(m, s)) {
                            solid.tris(&mut tris);
                        }
                    }
                }
                Some(tris)
            });
            let mut occluders = Vec::with_capacity(made.iter().flatten().map(Vec::len).sum());
            for tris in made {
                occluders.extend(tris?);
            }
            Scene::bare(occluders).raster_cancellable(
                (cam, Some(clip), None),
                (w, h),
                |_| true,
                None,
                &|_| None,
                (&mut tiles.depth, &mut hit, &mut lit),
                cancelled,
            );
            tiles.refresh();
            pending = rest.into_iter().filter(|i| tiles.may_show_on(clip, screens.get(*i).and_then(Option::as_ref))).collect();
            batch *= 2;
        }
        // What can show, in the order of the elements.
        let screened: Vec<_> = boxes.iter().zip(&screens).collect();
        let kept: Vec<&Boxed3> =
            in_order(&screened, |(b, s)| tiles.may_show_on(clip, s.as_ref()).then_some(*b)).into_iter().flatten().collect();
        let groups: Vec<&[&Boxed3]> = kept.chunks(TRIS_AT_ONCE).collect();
        let made = in_order(&groups, |group| {
            let mut components = crate::component_geometry::Components::new(m);
            let mut tris = Vec::new();
            for b in group.iter().copied() {
                if cancelled() {
                    return None;
                }
                make(b, &mut components, &mut tris);
            }
            Some(tris)
        });
        let mut tris = Vec::with_capacity(made.iter().flatten().map(Vec::len).sum());
        for part in made {
            tris.extend(part?);
        }
        Some(tris)
    }

    /// A section's scene of `tris` ([`Scene::section_tris`]): their faces and planes.
    pub(crate) fn section_of(m: &Model, tris: Vec<Tri>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        if cancelled() {
            return None;
        }
        let rules: HashMap<Id, Rule> = rules_of(m, tris.iter().map(|t| t.owner));
        let faces: Vec<&'static str> = in_order(&tris, |t| rules.get(&t.owner).map_or("", |r| r.face(&t.p)));
        if cancelled() {
            return None;
        }
        let planes = planes(&tris).into_iter().map(plane_number).collect();
        if cancelled() {
            return None;
        }
        Some(Scene {
            planes,
            faces: Arc::new(faces.into_iter().collect()),
            // Hidden line: no textures, so no frames for them.
            scans: scans_of(m),
            ..Scene::bare(tris)
        })
    }

    /// Its triangles, as a list.
    pub(crate) fn into_tris(self) -> Vec<Tri> {
        self.tris.into_list()
    }

    /// Its triangles, as a list, the scene kept.
    #[cfg(test)]
    pub(crate) fn tris_list(&self) -> Vec<Tri> {
        self.tris.clone().into_list()
    }

    /// The scene turned `degrees` counter-clockwise about the vertical through `about`, and moved so `about` is at the origin:
    /// what a card draws a section or an elevation from, looking along an axis of the model, so the section's clip is a box
    /// ([`card_view`]). Each triangle keeps its plane's number, worked out before it was turned, so a turn's rounding never parts
    /// a face in two and draws an edge across it; copies are left as triangles of their own.
    pub(crate) fn turned(mut self, about: P3, degrees: f64) -> Scene {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let spin = move |v: P3| [v[0] * cos - v[1] * sin, v[0] * sin + v[1] * cos, v[2]];
        let turn = move |p: P3| spin(sub(p, about));
        let tris: Vec<Tri> = std::mem::take(&mut self.tris)
            .into_list()
            .into_iter()
            .map(|mut t| {
                t.p = t.p.map(turn);
                t
            })
            .collect();
        self.tris = tris.into();
        for n in self.smooth.iter_mut().flatten() {
            *n = Arc::new(n.map(spin));
        }
        for scan in &mut self.scans {
            scan.at = turn(scan.at);
            let (c, s) = scan.turn;
            scan.turn = (c * cos - s * sin, s * cos + c * sin);
            scan.corners = scan.corners.map(turn);
        }
        for (_, _, corners) in &mut self.levels {
            *corners = corners.map(turn);
        }
        self.placements.clear();
        self.shapes.clear();
        self.shape_keys.clear();
        self.spans.clear();
        self.edges = OnceLock::new();
        self.near = OnceLock::new();
        self
    }

    /// A scene of `tris` alone: no planes, faces, textures, smooth normals, levels or scans.
    fn bare(tris: Vec<Tri>) -> Scene {
        Scene {
            tris: tris.into(),
            planes: Vec::new(),
            smooth: Vec::new(),
            faces: Arc::default(),
            shared: tris::Shared::default(),
            skins: Vec::new(),
            frames: BTreeMap::new(),
            masses: BTreeSet::new(),
            levels: Vec::new(),
            scans: Vec::new(),
            edges: OnceLock::new(),
            near: OnceLock::new(),
            placements: Vec::new(),
            shapes: Vec::new(),
            shape_keys: HashMap::new(),
            spans: Vec::new(),
            table: PlaneTable::default(),
        }
    }
}

/// The samplers of the textures among `tris` that `skins` hasn't yet.
fn skins_for(m: &Model, skins: &mut [Option<Sampler>], tris: &[Tri]) {
    skins_of(m, skins, &textures(tris));
}

/// The textures `tris` use, by id.
fn textures(tris: &[Tri]) -> BTreeSet<u32> {
    tris.iter().map(Tri::texture).filter(|t| *t > 0).collect()
}

/// The samplers of the textures `used` that `skins` hasn't yet.
fn skins_of(m: &Model, skins: &mut [Option<Sampler>], used: &BTreeSet<u32>) {
    for &id in used {
        let found = m.materials.values().nth(id as usize - 1);
        if let (Some(x), Some(slot @ None)) = (found, skins.get_mut(id as usize)) {
            *slot = x.texture.as_ref().and_then(|t| Sampler::new(t, x.color, &m.images));
        }
    }
}

/// What a scene takes of the whole model, not of each element's triangles: the masses, each level's plane, and the scans. A
/// level with no extent of its own spans the model's ([`Model::model_extent`]), found from the boxes round each element's
/// triangles, `spans`, which hold the corners of its solids.
#[allow(clippy::type_complexity)]
fn whole_model(m: &Model, spans: &[Span]) -> (BTreeSet<Id>, Vec<(Id, String, [P3; 4])>, Vec<Scan>) {
    let masses = m.elements.iter().filter(|(_, e)| matches!(e, Element::Mass(_))).map(|(id, _)| *id).collect();
    let default = std::cell::OnceCell::new();
    let extent = || m.model_extent_of(spans.iter().flat_map(|s| [P2(s.bounds[0][0], s.bounds[0][1]), P2(s.bounds[1][0], s.bounds[1][1])]));
    let levels = m
        .levels()
        .into_iter()
        .map(|(id, l)| {
            let [lo, hi] = l.extent.unwrap_or_else(|| *default.get_or_init(extent));
            let z = l.elevation;
            (id, l.name.clone(), [[lo.0, lo.1, z], [hi.0, lo.1, z], [hi.0, hi.1, z], [lo.0, hi.1, z]])
        })
        .collect();
    (masses, levels, scans_of(m))
}

/// How many elements a thread makes the triangles of at a time.
const TRIS_AT_ONCE: usize = 256;

/// `f` of each item, in their order, on the render threads when there are enough to pay for it: the same list either way.
fn in_order<T: Sync, U: Send>(items: &[T], f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    match (items.len() >= 1000).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| items.par_iter().map(&f).collect())
        }
        None => items.iter().map(f).collect(),
    }
}

/// What a section's scene is made of, as `render::SectionWork` holds it: the model's solids but the components', where each
/// element's are among them, and each element's farthest points ([`extremes`]).
pub(crate) type Work<'a> = (&'a PreparedSolids, &'a HashMap<Id, std::ops::Range<usize>>, &'a [(Id, Vec<P3>)], &'a [Option<[P3; 2]>]);

/// An element, the box round it (none where it isn't known) and where its solids are in the list (a component's are made
/// only when it shows).
type Boxed3 = (Id, Option<[P3; 2]>, std::ops::Range<usize>);

/// How [`Scene::section_tris`] makes an element's triangles.
type MakeTris<'a> = dyn Fn(&Boxed3, &mut crate::component_geometry::Components, &mut Vec<Tri>) + Sync + 'a;

/// What a section's picture before an edit was made of, and where the edit is: what [`Scene::section_tris`] makes the same
/// picture's scene from after it.
pub(crate) struct SectionAgain<'a> {
    /// The triangles of its scene, in the order of their elements.
    pub(crate) old: Vec<Tri>,
    /// The boxes of what the edit made again, before and after.
    pub(crate) regions: &'a [[P3; 2]],
    /// What the edit made again.
    pub(crate) made: &'a BTreeSet<Id>,
    /// Every element that may show where on the screen the edit is, and maybe more (what the edit made again among them).
    pub(crate) candidates: &'a BTreeSet<Id>,
}

impl SectionAgain<'_> {
    /// The scene's triangles: of each element that may show where on the screen the edit is (of `boxes`, its candidates), as
    /// the scene makes them; of every other, what the scene before held of it.
    fn tris(
        self,
        m: &Model,
        (boxes, screens): (&[Boxed3], &[Option<[f64; 6]>]),
        (w, h): (usize, usize),
        (clip, project): (&Clip, &Projector),
        make: &MakeTris<'_>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<Tri>> {
        // Where on the screen the edit is: where it can't be told, everywhere.
        let everywhere = [f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY];
        let rects: Vec<[f64; 6]> = self.regions.iter().map(|r| Tiles::screen(project, r).unwrap_or(everywhere)).collect();
        let meets = |s: &[f64; 6], r: &[f64; 6]| s[0] <= r[1] + 1.0 && r[0] - 1.0 <= s[1] && s[2] <= r[3] + 1.0 && r[2] - 1.0 <= s[3];
        // Nothing drawn yet: where the picture, its crop, the line and the far clip let it show.
        let open = Tiles::of(vec![f32::NEG_INFINITY; w * h], w, h);
        let listed: Vec<(&Boxed3, &Option<[f64; 6]>)> = boxes.iter().zip(screens).collect();
        let fresh: Vec<bool> = in_order(&listed, |((id, ..), s)| {
            let there = self.made.contains(id) || s.as_ref().is_none_or(|s| rects.iter().any(|r| meets(s, r)));
            there && open.may_show_on(clip, s.as_ref())
        });
        if cancelled() {
            return None;
        }
        let made: Vec<&Boxed3> = boxes.iter().zip(&fresh).filter(|(_, f)| **f).map(|(b, _)| b).collect();
        let groups: Vec<&[&Boxed3]> = made.chunks(TRIS_AT_ONCE).collect();
        let made = in_order(&groups, |group| {
            let mut components = crate::component_geometry::Components::new(m);
            let mut each = Vec::with_capacity(group.len());
            for b in group.iter().copied() {
                if cancelled() {
                    return None;
                }
                let mut tris = Vec::new();
                make(b, &mut components, &mut tris);
                each.push(tris);
            }
            Some(each)
        });
        let made = made.into_iter().collect::<Option<Vec<Vec<Vec<Tri>>>>>()?.into_iter().flatten();
        let ids: Vec<Id> = boxes.iter().zip(&fresh).filter(|(_, f)| **f).map(|((id, ..), _)| *id).collect();
        // What is left out of the triangles before: what the edit made again, and what is made again here; in order.
        let mut gone: Vec<Id> = self.made.iter().chain(&ids).copied().collect();
        gone.sort_unstable();
        let mut fresh = ids.into_iter().zip(made).peekable();
        let mut gone = gone.into_iter().peekable();
        let mut out = Vec::with_capacity(self.old.len());
        for t in self.old {
            // What is made again before it, in the order of the elements.
            while let Some((_, tris)) = fresh.next_if(|(id, _)| *id <= t.owner) {
                out.extend(tris);
            }
            while gone.next_if(|g| *g < t.owner).is_some() {}
            if gone.peek() != Some(&t.owner) {
                out.push(t);
            }
        }
        out.extend(fresh.flat_map(|(_, tris)| tris));
        (!cancelled()).then_some(out)
    }
}

/// The box round `points`, lowest corner and highest; none for no points.
pub(crate) fn bounds(points: impl Iterator<Item = P3>) -> Option<[P3; 2]> {
    points.fold(None, |b, p| {
        Some(match b {
            None => [p, p],
            Some([lo, hi]) => [std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))],
        })
    })
}

/// A picture's depth buffer as tiles of [`Tiles::SIDE`] px, each keeping its farthest depth: what an element must be nearer
/// than somewhere to show.
struct Tiles {
    far: Vec<f32>,
    depth: Vec<f32>,
    across: usize,
    w: usize,
    h: usize,
}

impl Tiles {
    const SIDE: usize = 8;
    /// The most pixels an element is tested over one by one.
    const PIXELS: usize = 1024;

    fn of(depth: Vec<f32>, w: usize, h: usize) -> Tiles {
        let across = w.div_ceil(Self::SIDE);
        let mut far = vec![f32::INFINITY; across * h.div_ceil(Self::SIDE)];
        for (k, d) in depth.iter().enumerate() {
            let t = (k / w) / Self::SIDE * across + (k % w) / Self::SIDE;
            if let Some(f) = far.get_mut(t) {
                *f = f.min(*d);
            }
        }
        Tiles { far, depth, across, w, h }
    }

    /// Box `b` through `project`: across, down and toward the camera, each lowest and highest; none where a corner isn't
    /// of finite numbers.
    fn screen(project: &Projector, b: &[P3; 2]) -> Option<[f64; 6]> {
        let corners = (0..8).map(|k| [b[k & 1][0], b[(k >> 1) & 1][1], b[(k >> 2) & 1][2]]).map(|p| project.at(p));
        let mut s = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
        for (x, y, z) in corners {
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                return None;
            }
            s = [s[0].min(x), s[1].max(x), s[2].min(y), s[3].max(y), s[4].min(z), s[5].max(z)];
        }
        Some(s)
    }

    /// The farthest depth of each tile again, after more was drawn into the depths.
    fn refresh(&mut self) {
        self.far.iter_mut().for_each(|f| *f = f32::INFINITY);
        for (k, d) in self.depth.iter().enumerate() {
            let t = (k / self.w) / Self::SIDE * self.across + (k % self.w) / Self::SIDE;
            if let Some(f) = self.far.get_mut(t) {
                *f = f.min(*d);
            }
        }
    }

    /// Whether what lies in a box, `s` on the screen ([`Tiles::screen`]; none, and it may), may win a pixel of a picture
    /// through `clip`: it lies in the picture, past the line and before the far clip, and somewhere nearer than the
    /// farthest depth of a tile it covers. Depths are toward the camera, a pixel kept where a surface is nearer than what it
    /// has; a margin covers the rounding of a triangle's depth from its corners' and of the depths kept as `f32`.
    fn may_show_on(&self, clip: &Clip, s: Option<&[f64; 6]>) -> bool {
        let Some(&[x0, x1, y0, y1, z0, z1]) = s else { return true };
        let slack = |z: f64| 1e-3 + 1e-6 * z.abs();
        // Outside the picture, or its crop; cut away before the line; past the far clip.
        let (w, h) = (self.w as f64, self.h as f64);
        if x1 < -1.0
            || y1 < -1.0
            || x0 > w + 1.0
            || y0 > h + 1.0
            || x1 < clip.x.0 - 1.0
            || x0 > clip.x.1 + 1.0
            || y1 < clip.y.0 - 1.0
            || y0 > clip.y.1 + 1.0
        {
            return false;
        }
        if z0 > clip.near + slack(z0) || clip.far.is_some_and(|f| z1 < clip.near - f - slack(z1)) {
            return false;
        }
        // The pixels whose middles it may cover (a pixel is drawn where its middle is in a triangle, to a hair): none, and it shows
        // nowhere.
        let first = |v: f64| (v - 0.5 - 1e-3).ceil().max(0.0);
        let last = |v: f64, n: usize| (v - 0.5 + 1e-3).floor().min(n as f64 - 1.0);
        let (px0, px1, py0, py1) = (first(x0), last(x1, self.w), first(y0), last(y1, self.h));
        if px0 > px1 || py0 > py1 {
            return false;
        }
        let (px0, px1, py0, py1) = (px0 as usize, px1 as usize, py0 as usize, py1 as usize);
        let nearer = |f: f32| z1 + slack(z1) >= f64::from(f);
        // By tile first: nearer than none of its tiles' farthest depths, it is behind everywhere.
        let (tx0, tx1, ty0, ty1) = (px0 / Self::SIDE, px1 / Self::SIDE, py0 / Self::SIDE, py1 / Self::SIDE);
        if !(ty0..=ty1).any(|ty| (tx0..=tx1).any(|tx| self.far.get(ty * self.across + tx).is_none_or(|f| nearer(*f)))) {
            return false;
        }
        // Small, then pixel by pixel: a tile it touches may hold what it is behind and, beside it, what it isn't.
        if (px1 - px0 + 1) * (py1 - py0 + 1) > Self::PIXELS {
            return true;
        }
        (py0..=py1).any(|y| (px0..=px1).any(|x| self.depth.get(y * self.w + x).is_none_or(|d| nearer(*d))))
    }
}

/// Each paintable element's rule for naming the faces of its triangles, of `owners`.
fn rules_of(m: &Model, owners: impl Iterator<Item = Id>) -> HashMap<Id, Rule> {
    let mut rules = HashMap::new();
    for id in owners {
        if rules.contains_key(&id) {
            continue;
        }
        let rule = match m.elements.get(id) {
            Some(Element::Wall(w)) => Some(Rule::Wall(Axis::of(w))),
            Some(e) if matches!(e.category(), "floor" | "roof" | "ceiling") => Some(Rule::Slab),
            Some(e) if paint::faces(e.category()).contains(&"all") => Some(Rule::Whole),
            _ => None,
        };
        if let Some(r) = rule {
            rules.insert(id, r);
        }
    }
    rules
}

/// The scans the model's point clouds place.
fn scans_of(m: &Model) -> Vec<Scan> {
    m.rare("pointcloud")
        .iter()
        .filter_map(|id| {
            let Some(Element::PointCloud(pc)) = m.elements.get(*id) else { return None };
            let cloud = m.clouds.get(&pc.cloud)?;
            let (points, colours) = (cloud.shared_points(), cloud.shared_colours());
            let (lo, hi) = m.cloud_box(*id)?;
            let corners = std::array::from_fn(|k| std::array::from_fn(|axis| if k >> axis & 1 == 0 { lo[axis] } else { hi[axis] }));
            let (sin, cos) = pc.angle.to_radians().sin_cos();
            let at = [pc.at.0, pc.at.1, m.elevation(pc.level) + pc.offset];
            Some(Scan { owner: *id, points, colours, at, turn: (cos, sin), corners })
        })
        .collect()
}

impl Scene {
    /// How many triangles `look` shows: the number [`facets`](Self::facets) yields.
    pub(crate) fn shown(&self, look: &Look) -> usize {
        let plain = look.is_plain();
        self.tris.iter().filter(|t| (plain || t.seen_in(look)) && look.forms_show(t.vis, false)).count()
    }

    /// The triangles `look` shows, in the scene's order and as a picture shades them, for a file to hold: what the card's mesh
    /// is made of, less the textures and the edges.
    pub(crate) fn facets<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = Facet> + 'a {
        let plain = look.is_plain();
        self.tris.iter().enumerate().filter(move |(_, t)| (plain || t.seen_in(look)) && look.forms_show(t.vis, false)).map(move |(i, t)| {
            let face = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            let curve = self.smooth.get(i).and_then(Option::as_deref);
            // A curve's corners shade across their facets; one that comes out to nothing takes the triangle's own.
            let normals = std::array::from_fn(|k| {
                let n = curve.map_or(face, |n| unit(n[k]));
                if dot(n, n) > 0.5 { n } else { face }
            });
            Facet { owner: t.owner, corners: t.p, normals, color: t.surface(look), clearness: t.alpha(look).min(100) }
        })
    }

    /// A view of the whole model from `azimuth` and `elevation` (degrees), fitted into the picture.
    pub fn fit(&self, azimuth: f64, elevation: f64, width: u32, height: u32) -> Camera {
        self.fit_in(azimuth, elevation, width, height, &Look::default())
    }

    /// A view of what `look` shows of the model, fitted into the picture: built geometry and its levels,
    /// with scans included only when no built geometry is shown.
    pub fn fit_in(&self, azimuth: f64, elevation: f64, width: u32, height: u32, look: &Look) -> Camera {
        let cam = Camera { azimuth, elevation, scale: 1.0, target: [0.0; 3], width, height, lens: None };
        self.fit_from(cam, look)
    }

    fn fitting_points<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = P3> + 'a {
        let built = self.tris.iter().any(|t| look.shows(t.owner));
        let solids = self.tris.iter().filter(|t| t.seen_in(look)).flat_map(|t| t.p);
        let levels = self.levels.iter().filter(|(id, ..)| look.shows(*id)).flat_map(|(.., c)| *c);
        let scans = self.scans.iter().filter(move |s| !built && look.shows(s.owner)).flat_map(|s| s.corners);
        solids.chain(levels).chain(scans)
    }

    /// What `look` shows of the model, fitted into `cam`'s picture from where it looks and through its lens: in perspective,
    /// with the eye as far back as lets all of it in.
    pub fn fit_from(&self, cam: Camera, look: &Look) -> Camera {
        let fitted = self.fit_parallel(Camera { lens: None, ..cam }, look);
        let Some(lens) = cam.lens else { return fitted };
        let cam = Camera { lens: Some(lens), ..fitted };
        let Some(f) = cam.focal() else { return cam };
        // All of it within a ball round the target, and the ball within the narrower side of the picture.
        let reach = self.fitting_points(look).map(|p| dot(sub(p, cam.target), sub(p, cam.target)).sqrt()).fold(0.0, f64::max);
        let half = (f64::from(cam.width.min(cam.height)) / 2.0 - MARGIN).max(1.0);
        let d = reach.max(1000.0) / (half / f).atan().sin().max(1e-9);
        Camera { scale: (f / d).clamp(1e-6, 50.0), ..cam }
    }

    fn fit_parallel(&self, cam: Camera, look: &Look) -> Camera {
        let (width, height) = (cam.width, cam.height);
        let mut cam = Camera { elevation: cam.elevation.clamp(-89.0, 89.0), scale: 1.0, target: [0.0; 3], ..cam };
        let room = |px: u32| (f64::from(px) - 2.0 * MARGIN).max(1.0);
        // The points gone through as they come, never gathered: a big scene's would be gigabytes.
        let Some((target, w, h)) = extent_of(&cam, || self.fitting_points(look)) else {
            cam.scale = room(width).min(room(height)) / 10_000.0;
            return cam;
        };
        cam.target = target;
        cam.scale = (room(width) / w.max(1000.0)).min(room(height) / h.max(1000.0)).clamp(1e-6, 50.0);
        // The levels' names take room at the scale that gives: fitted again with their heads.
        let heads: Vec<P3> = self.level_heads(&cam).into_iter().filter(|h| look.shows(h.level)).flat_map(|h| h.corners).collect();
        if let Some((target, w, h)) = extent_of(&cam, || self.fitting_points(look).chain(heads.iter().copied())) {
            cam.target = target;
            cam.scale = (room(width) / w.max(1000.0)).min(room(height) / h.max(1000.0)).clamp(1e-6, 50.0);
        }
        cam
    }

    /// Each level's head as `cam` sees it: see [`LevelHead`].
    /// The elements a selection box between pixels `a` and `b` of the picture through `cam` picks, of those `look` shows: from
    /// the left (`crossing` false) those wholly inside it, from the right those it touches too. As Revit's, it goes by where
    /// the model is, not what's in front: what lies behind something else is boxed as well.
    pub fn in_box(&self, cam: &Camera, a: (f64, f64), b: (f64, f64), crossing: bool, look: &Look) -> Vec<Id> {
        let (lo, hi) = (P2(a.0.min(b.0), a.1.min(b.1)), P2(a.0.max(b.0), a.1.max(b.1)));
        let inside = |q: P2| q.0 >= lo.0 && q.0 <= hi.0 && q.1 >= lo.1 && q.1 <= hi.1;
        let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)];
        // Whether triangle `t`, on screen, overlaps the box: a corner of either in the other, or an edge of each across.
        let touches = |t: &[P2; 3]| {
            t.iter().any(|q| inside(*q))
                || corners.iter().any(|c| geom::contains(t, *c))
                || geom::ring_edges(t).any(|(p, q)| {
                    geom::ring_edges(&corners).any(|(c, d)| {
                        geom::line_intersection(p, q, c, d).is_some_and(|x| {
                            let on = |a: P2, b: P2| geom::dist_to_segment(x, a, b) <= 1e-9 * a.dist(b).max(1.0);
                            on(p, q) && on(c, d)
                        })
                    })
                })
        };
        // Each element: whether all of it is inside, and whether any of it is.
        let mut seen: BTreeMap<Id, (bool, bool)> = BTreeMap::new();
        for t in self.tris.iter().filter(|t| t.seen_in(look) && !crate::link::is_linked(t.owner)) {
            let on = t.p.map(|p| {
                let (x, y, _) = cam.project(p);
                P2(x, y)
            });
            if on.iter().any(|q| !(q.0.is_finite() && q.1.is_finite())) {
                continue;
            }
            let e = seen.entry(t.owner).or_insert((true, false));
            *e = (e.0 && on.iter().all(|q| inside(*q)), e.1 || (crossing && touches(&on)) || on.iter().any(|q| inside(*q)));
        }
        // The levels, which are lines and a head over the picture rather than surfaces: by what of them is drawn, as Revit
        // boxes them, the far edges of each plane and its head.
        let shown = |id: Id| look.shows(id).then_some((Rgb(0, 0, 0), false));
        for marks in level_marks(&self.levels, cam, &shown) {
            let head = marks.head.iter().copied();
            let ends = marks.lines.iter().filter(|(_, w)| *w == 2).flat_map(|([a, b], _)| [*a, *b]);
            let on: Vec<P2> = head
                .chain(ends)
                .map(|p| {
                    let (x, y, _) = cam.project(p);
                    P2(x, y)
                })
                .collect();
            if on.is_empty() || on.iter().any(|q| !(q.0.is_finite() && q.1.is_finite())) {
                continue;
            }
            let all = on.iter().all(|q| inside(*q));
            let any = on.iter().any(|q| inside(*q)) || (crossing && on.chunks(2).any(|s| s.len() == 2 && touches(&[s[0], s[1], s[1]])));
            seen.insert(marks.id, (all, any));
        }
        seen.into_iter().filter(|(_, (all, any))| if crossing { *any } else { *all }).map(|(id, _)| id).collect()
    }

    /// The triangle of what `look` shows nearest the camera at pixel `at`, and how near (as `project` says): none where
    /// nothing is, or only what the section box cuts away.
    fn hit(&self, cam: &Camera, at: (f64, f64), look: &Look) -> Option<(f64, usize)> {
        match self.hit_near(cam, at, look) {
            Some(hit) => hit,
            None => self.hit_among(cam, at, look, 0..self.tris.len()),
        }
    }

    /// [`hit`](Self::hit) among every triangle: the twin tests hold the hierarchy's to.
    #[cfg(test)]
    fn hit_every(&self, cam: &Camera, at: (f64, f64), look: &Look) -> Option<(f64, usize)> {
        self.hit_among(cam, at, look, 0..self.tris.len())
    }

    /// The nearest triangle at pixel `at` of `among`, in order, that `look` shows.
    fn hit_among(&self, cam: &Camera, at: (f64, f64), look: &Look, among: impl Iterator<Item = usize>) -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        let k = cam.projector();
        for i in among {
            if let Some(z) = self.covers((cam, &k), at, look, i)
                && best.is_none_or(|(d, _)| z > d)
            {
                best = Some((z, i));
            }
        }
        best
    }

    /// How near the camera triangle `i` is at pixel `at`, where it covers it and `look` shows it there (none else): the test
    /// a pick makes of each triangle.
    fn covers(&self, (cam, k): (&Camera, &Projector), at: (f64, f64), look: &Look, i: usize) -> Option<f64> {
        self.depth_at(cam, &self.projected(k, look, i)?, at, look)
    }

    /// Triangle `i`'s corners as `k` projects them, where `look` shows it and it is no linked model's.
    fn projected(&self, k: &Projector, look: &Look, i: usize) -> Option<[(f64, f64, f64); 3]> {
        let t = self.tris.get(i).filter(|t| t.seen_in(look) && !crate::link::is_linked(t.owner))?;
        Some(t.p.map(|p| k.at(p)))
    }

    /// How near the camera the triangle whose corners project to `q` is at pixel `at`, where it covers it and `look` keeps
    /// what is there.
    fn depth_at(&self, cam: &Camera, &[a, b, c]: &[(f64, f64, f64); 3], at: (f64, f64), look: &Look) -> Option<f64> {
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area.is_nan() || area.abs() <= 1e-12 {
            return None;
        }
        // Its share of each corner at the pixel: all three at least none, it's inside.
        let wa = ((b.0 - at.0) * (c.1 - at.1) - (b.1 - at.1) * (c.0 - at.0)) / area;
        let wb = ((c.0 - at.0) * (a.1 - at.1) - (c.1 - at.1) * (a.0 - at.0)) / area;
        let wc = 1.0 - wa - wb;
        if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
            return None;
        }
        let z = wa * a.2 + wb * b.2 + wc * c.2;
        (z.is_finite() && kept(look, cam.at_depth(at, z))).then_some(z)
    }

    /// The face of the model at pixel `at` through `cam`, of what `look` shows: where on it, which way it faces (toward the
    /// camera), whose it is, and its triangles: the element's triangles in that face, which two faces in one plane are two
    /// of. As a work plane is set on a surface.
    pub fn face_at(&self, cam: &Camera, at: (f64, f64), look: &Look) -> Option<Face> {
        let (z, i) = self.hit(cam, at, look)?;
        let t = self.tris.get(i)?;
        let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
        let (back, ..) = cam.axes();
        let normal = if dot(n, back) < 0.0 { mul(n, -1.0) } else { n };
        let plane = self.planes.get(i).copied();
        let tris = self.tris.iter().zip(&self.planes).filter(|(o, k)| o.owner == t.owner && Some(**k) == plane).map(|(o, _)| o.p).collect();
        Some(Face { at: cam.at_depth(at, z), normal, owner: t.owner, tris })
    }

    /// The corner of what `look` shows nearest pixel `at`, within `reach` pixels, that the camera sees (nothing nearer hides
    /// it): what a picked point snaps to, as a dimension's ends snap to corners in plan. A corner of a triangle in front at a
    /// pixel near it ([`seen_near`](Self::seen_near)), so what is behind the face in front is never weighed.
    pub fn corner_near(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<P3> {
        let seen = self.seen_near(cam, at, reach, look, false);
        self.corner_among(cam, at, reach, look, seen.into_iter(), false)
    }

    /// [`corner_near`](Self::corner_near) among every triangle: the twin tests hold the hierarchy's to.
    #[cfg(test)]
    fn corner_near_every(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<P3> {
        let seen = self.seen_near(cam, at, reach, look, true);
        self.corner_among(cam, at, reach, look, seen.into_iter(), true)
    }

    /// [`corner_near`](Self::corner_near) among the corners of `among`, in order; `every`, seen through every triangle.
    fn corner_among(
        &self,
        cam: &Camera,
        at: (f64, f64),
        reach: f64,
        look: &Look,
        among: impl Iterator<Item = usize>,
        every: bool,
    ) -> Option<P3> {
        let k = cam.projector();
        let mut near: Vec<(f64, P3)> = among
            .filter_map(|i| self.tris.get(i))
            .filter(|t| t.seen_in(look) && !crate::link::is_linked(t.owner))
            .flat_map(|t| t.p)
            .filter_map(|p| {
                let (x, y, _) = k.at(p);
                let d = ((x - at.0).powi(2) + (y - at.1).powi(2)).sqrt();
                (d <= reach).then_some((d, p))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.dedup_by(|a, b| sub(a.1, b.1).iter().all(|v| v.abs() < TOL));
        // Seen where what's in front at its pixel is it, or no nearer than it: to a millimetre, and a little more for
        // the pixel's slant across a face seen edge on.
        near.into_iter().take(16).map(|(_, p)| p).find(|p| {
            let (x, y, z) = k.at(*p);
            kept(look, *p) && self.unhidden((cam, &k), (x, y), look, z + 1.0 + 2.0 / cam.scale.max(1e-9), every)
        })
    }

    /// Whether nothing `look` shows at pixel `at` is nearer the camera than `limit`: what sees a corner or an edge's point.
    /// `every`, looked for among every triangle.
    fn unhidden(&self, (cam, k): (&Camera, &Projector), at: (f64, f64), look: &Look, limit: f64, every: bool) -> bool {
        if !every && let Some(hidden) = self.hidden_near((cam, k), at, look, limit) {
            return !hidden;
        }
        let hit = if every { self.hit_among(cam, at, look, 0..self.tris.len()) } else { self.hit(cam, at, look) };
        hit.is_none_or(|(d, _)| d <= limit)
    }

    /// The edge of what `look` shows that passes nearest pixel `at`, within `reach` pixels, where the camera sees it: its
    /// ends, and its point nearest the pixel. What a dimension in a 3D view picks to measure square to.
    /// A side of a triangle in front at a pixel near it, as for [`corner_near`](Self::corner_near).
    pub fn edge_near(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<([P3; 2], P3)> {
        let seen = self.seen_near(cam, at, reach, look, false);
        self.edge_among(cam, at, reach, look, &self.edges_seen(cam, at, reach, &seen, false), false)
    }

    /// [`edge_near`](Self::edge_near) among every edge: the twin tests hold the hierarchy's to.
    #[cfg(test)]
    fn edge_near_every(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<([P3; 2], P3)> {
        let seen = self.seen_near(cam, at, reach, look, true);
        self.edge_among(cam, at, reach, look, &self.edges_seen(cam, at, reach, &seen, true), true)
    }

    /// [`edge_near`](Self::edge_near) among the edges `among`, in order; `every`, seen through every triangle.
    fn edge_among(
        &self,
        cam: &Camera,
        at: (f64, f64),
        reach: f64,
        look: &Look,
        edges: &[(usize, [P3; 2])],
        every: bool,
    ) -> Option<([P3; 2], P3)> {
        let k = cam.projector();
        let mut near: Vec<(f64, [P3; 2], P3)> = edges
            .iter()
            .filter(|(i, _)| self.tris.get(*i).is_some_and(|t| t.seen_in(look) && !crate::link::is_linked(t.owner)))
            .filter_map(|&(_, [a, b])| {
                let [a, b] = k.line_in_front(a, b)?;
                let ((ax, ay, _), (bx, by, _)) = (k.at(a), k.at(b));
                let (dx, dy) = (bx - ax, by - ay);
                let l = dx * dx + dy * dy;
                let t = if l > 0.0 { (((at.0 - ax) * dx + (at.1 - ay) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
                let d = (ax + dx * t - at.0).hypot(ay + dy * t - at.1);
                (d.is_finite() && d <= reach).then(|| (d, [a, b], add(a, mul(sub(b, a), t))))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Seen where its point is: nothing nearer the camera there, as a corner is seen.
        near.into_iter().take(16).map(|(_, e, p)| (e, p)).find(|(_, p)| {
            let (x, y, z) = k.at(*p);
            kept(look, *p) && self.unhidden((cam, &k), (x, y), look, z + 1.0 + 2.0 / cam.scale.max(1e-9), every)
        })
    }

    pub fn level_heads(&self, cam: &Camera) -> Vec<LevelHead> {
        heads(&self.levels, cam)
    }

    /// The picture `cam` takes. Elements in `tints` show halfway to their tint, and their edges in it.
    pub fn render(&self, cam: &Camera, tints: &[(Id, Rgb)]) -> Image {
        self.render_in(cam, tints, &Look::default())
    }

    /// The picture `cam` takes of what `look` shows, in the colours it gives.
    pub fn render_in(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look) -> Image {
        self.picture(cam, None, tints, look)
    }

    /// The picture `cam` takes of what `look` shows, at `scale` of the view's pixels. A [`PictureScale::Half`] picture is
    /// stretched over the view: its own pixels are half the view's on each axis, while its view coordinates stay the view's.
    pub fn render_in_scaled(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look, scale: PictureScale) -> Image {
        self.picture_cancellable_scaled(cam, None, tints, look, scale, &|| false)
    }

    /// A section's or an elevation's picture: what `clip` keeps, in hidden line (faces the paper's
    /// colour, edges dark), for the cut to be drawn over.
    pub fn cut(&self, cam: &Camera, clip: &Clip, tints: &[(Id, Rgb)]) -> Image {
        self.cut_in(cam, clip, tints, &Look::default())
    }

    /// A section's or an elevation's picture of what `look` shows.
    pub fn cut_in(&self, cam: &Camera, clip: &Clip, tints: &[(Id, Rgb)], look: &Look) -> Image {
        self.picture(cam, Some(clip), tints, look)
    }

    /// The triangles `keep` takes, drawn into `into`'s depths and hits: the nearest at each pixel of a
    /// `size` picture through `cam`; with `front`, only where they are nearer than its depths. Where
    /// `lights` says how lit a triangle's corners are (a curve's), its pixels take the blend of the three.
    fn raster(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Tri) -> bool,
        front: Option<&[f32]>,
        lights: &dyn Fn(usize) -> Option<[f64; 3]>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
    ) {
        self.raster_cancellable((cam, clip, cut), (w, h), keep, front, lights, (depth, hit, lit), &|| false);
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_cancellable(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Tri) -> bool,
        front: Option<&[f32]>,
        lights: &dyn Fn(usize) -> Option<[f64; 3]>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) {
        // Project once, then bin in stable triangle order. Each job owns disjoint rows:
        // no locks, atomic depth writes, duplicate framebuffers, or depth-tie races.
        const ROWS: usize = RASTER_ROWS;
        let project = cam.projector();
        // A batch of triangles at a time, in their order, so what is projected is never all a big scene's: a pixel keeps the
        // first of those as near, and the batches come in order, so the picture is the one a single batch makes.
        const BATCH: usize = 1 << 20;
        let mut tris: Vec<Projected> = Vec::new();
        let mut bins: Vec<Vec<usize>> = vec![Vec::new(); h.div_ceil(ROWS)];
        let mut all = self.tris.iter().enumerate();
        let mut more = true;
        while more {
            tris.clear();
            bins.iter_mut().for_each(Vec::clear);
            more = false;
            for (i, t) in all.by_ref() {
                if i % 256 == 0 && cancelled() {
                    return;
                }
                if !keep(&t) || cut.is_some_and(|k| k.misses(&t)) {
                    continue;
                }
                // In perspective, what is in front of the eye: a triangle, or the one or two its near part makes.
                let (parts, count) = project.in_front(&t.p);
                let lit = lights(i);
                for part in parts.iter().take(count) {
                    let [a, b, c] = weighed(&t.p, part).map(|p| project.at(p));
                    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                    if area.is_nan() || area.abs() <= 1e-12 {
                        continue;
                    }
                    let (x0, x1) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
                    let (y0, y1) = (a.1.min(b.1).min(c.1), a.1.max(b.1).max(c.1));
                    if !(x1 >= 0.0 && x0 < w as f64 && y1 >= 0.0 && y0 < h as f64) {
                        continue;
                    }
                    let x = (x0.max(0.0) as usize, x1.min(w as f64 - 1.0) as usize);
                    let y = (y0.max(0.0) as usize, y1.min(h as f64 - 1.0) as usize);
                    let corners = lit.map(|l| part.map(|w| w[0] * l[0] + w[1] * l[1] + w[2] * l[2]));
                    let n = tris.len();
                    tris.push(Projected { id: i as u32, p: [a, b, c], area, x, y, corners });
                    for bin in bins.iter_mut().take(y.1 / ROWS + 1).skip(y.0 / ROWS) {
                        bin.push(n);
                    }
                }
                if tris.len() >= BATCH {
                    more = true;
                    break;
                }
            }
            if cancelled() {
                return;
            }
            self.raster_batch(&tris, &bins, (clip, cut), (w, h), front, (&mut *depth, &mut *hit, &mut *lit), cancelled);
        }
    }

    /// The triangles of a batch [`Scene::raster_cancellable`] projected and binned, drawn into the picture.
    #[allow(clippy::too_many_arguments)]
    fn raster_batch(
        &self,
        tris: &[Projected],
        bins: &[Vec<usize>],
        (clip, cut): (Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        front: Option<&[f32]>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) {
        const ROWS: usize = RASTER_ROWS;
        let stripe = |band: usize, (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32])| {
            let first = band * ROWS;
            let end = (first + ROWS).min(h);
            for &i in &bins[band] {
                if cancelled() {
                    return;
                }
                let t = &tris[i];
                let [a, b, c] = t.p;
                for py in t.y.0.max(first)..=t.y.1.min(end - 1) {
                    for px in t.x.0..=t.x.1 {
                        let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
                        let wa = ((b.0 - x) * (c.1 - y) - (b.1 - y) * (c.0 - x)) / t.area;
                        let wb = ((c.0 - x) * (a.1 - y) - (c.1 - y) * (a.0 - x)) / t.area;
                        let wc = 1.0 - wa - wb;
                        if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
                            continue;
                        }
                        let z = wa * a.2 + wb * b.2 + wc * c.2;
                        if clip.is_some_and(|k| {
                            z > k.near || k.far.is_some_and(|f| z < k.near - f) || x < k.x.0 || x > k.x.1 || y < k.y.0 || y > k.y.1
                        }) || cut.is_some_and(|k| !k.keeps(x, y, z))
                        {
                            continue;
                        }
                        let z = z as f32;
                        let global = py * w + px;
                        if front.is_some_and(|f| f.get(global).is_some_and(|d| z <= *d)) {
                            continue;
                        }
                        let k = (py - first) * w + px;
                        if let (Some(d), Some(s)) = (depth.get_mut(k), hit.get_mut(k))
                            && z > *d
                        {
                            (*d, *s) = (z, t.id);
                            if let (Some([ka, kb, kc]), Some(slot)) = (t.corners, lit.get_mut(k)) {
                                *slot = (wa * ka + wb * kb + wc * kc) as f32;
                            }
                        }
                    }
                }
            }
        };
        // A persistent bounded pool; keep CPU capacity for input, autosave and the OS.
        // If threads cannot be created (including restricted targets), render sequentially.
        let pool = (w * h >= POOL_PIXELS && tris.len() >= 32 && h > ROWS).then(render_pool).flatten();
        let size = w * ROWS;
        if let Some(pool) = pool {
            use rayon::prelude::*;
            pool.install(|| {
                depth
                    .par_chunks_mut(size)
                    .zip(hit.par_chunks_mut(size))
                    .zip(lit.par_chunks_mut(size))
                    .enumerate()
                    .for_each(|(i, ((d, h), l))| stripe(i, (d, h, l)))
            });
        } else {
            for (i, ((d, h), l)) in depth.chunks_mut(size).zip(hit.chunks_mut(size)).zip(lit.chunks_mut(size)).enumerate() {
                stripe(i, (d, h, l));
            }
        }
    }

    #[cfg(test)]
    fn raster_reference(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Tri) -> bool,
        front: Option<&[f32]>,
        lights: &dyn Fn(usize) -> Option<[f64; 3]>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
    ) {
        for (i, t) in self.tris.iter().enumerate() {
            if !keep(&t) || cut.is_some_and(|k| k.misses(&t)) {
                continue;
            }
            let [a, b, c] = t.p.map(|p| cam.project(p));
            let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            // Edge-on (or not a number): nothing to fill.
            if area.is_nan() || area.abs() <= 1e-12 {
                continue;
            }
            let (x0, x1) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
            let (y0, y1) = (a.1.min(b.1).min(c.1), a.1.max(b.1).max(c.1));
            if !(x1 >= 0.0 && x0 < w as f64 && y1 >= 0.0 && y0 < h as f64) {
                continue;
            }
            let corners = lights(i);
            for py in y0.max(0.0) as usize..=y1.min(h as f64 - 1.0) as usize {
                for px in x0.max(0.0) as usize..=x1.min(w as f64 - 1.0) as usize {
                    let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
                    // Barycentric weights; a hair's tolerance so neighbours leave no gap between them.
                    let wa = ((b.0 - x) * (c.1 - y) - (b.1 - y) * (c.0 - x)) / area;
                    let wb = ((c.0 - x) * (a.1 - y) - (c.1 - y) * (a.0 - x)) / area;
                    let wc = 1.0 - wa - wb;
                    if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
                        continue;
                    }
                    let z = wa * a.2 + wb * b.2 + wc * c.2;
                    if clip.is_some_and(|k| {
                        z > k.near || k.far.is_some_and(|f| z < k.near - f) || x < k.x.0 || x > k.x.1 || y < k.y.0 || y > k.y.1
                    }) || cut.is_some_and(|k| !k.keeps(x, y, z))
                    {
                        continue;
                    }
                    let z = z as f32;
                    let k = py * w + px;
                    if front.is_some_and(|f| f.get(k).is_some_and(|d| z <= *d)) {
                        continue;
                    }
                    if let (Some(d), Some(s)) = (depth.get_mut(k), hit.get_mut(k))
                        && z > *d
                    {
                        (*d, *s) = (z, i as u32);
                        if let (Some([ka, kb, kc]), Some(slot)) = (corners, lit.get_mut(k)) {
                            *slot = (wa * ka + wb * kb + wc * kc) as f32;
                        }
                    }
                }
            }
        }
    }

    /// The edges of the model's surfaces: where two meet at an angle (not one face, nor one curve, nor one plane) and where one
    /// ends, each as the triangle it is an edge of and its ends, in the order of their triangles.
    fn edges(&self) -> &[(usize, [P3; 2])] {
        self.edges_cancellable(&|| false).unwrap_or_default()
    }

    /// [`edges`](Self::edges), abandoned for a superseded view: none then, and nothing kept, so the next to ask finds them.
    pub(crate) fn edges_cancellable(&self, cancelled: &dyn Fn() -> bool) -> Option<&[(usize, [P3; 2])]> {
        if let Some(edges) = self.edges.get() {
            return Some(edges);
        }
        if cancelled() {
            return None;
        }
        // Each triangle's sides by their corners to a micron, as `facets` names them, sorted: a side's triangles lie together, in
        // the triangles' order. A list and not a map, which on a large model is most of a wireframe's wait and many times the room.
        let corner = |t: &Tri, k: usize| t.p.get(k % 3).copied().unwrap_or_default();
        let q = |p: P3| p.map(|x| (x * 1e3).round() as i64);
        let mut sides: Vec<([i64; 3], [i64; 3], usize)> = Vec::with_capacity(self.tris.len().saturating_mul(3));
        for (i, t) in self.tris.iter().enumerate() {
            if i % 8192 == 0 && cancelled() {
                return None;
            }
            for k in 0..3 {
                let (qa, qb) = (q(corner(&t, k)), q(corner(&t, k + 1)));
                if qa != qb {
                    sides.push((qa.min(qb), qa.max(qb), i * 3 + k));
                }
            }
        }
        if cancelled() {
            return None;
        }
        let pool = (sides.len() >= 1 << 16).then(render_pool).flatten();
        match pool {
            Some(pool) => {
                use rayon::prelude::*;
                pool.install(|| sides.par_sort_unstable());
            }
            None => sides.sort_unstable(),
        }
        if cancelled() {
            return None;
        }
        let plane = |side: usize| self.planes.get(side / 3).copied();
        let mut edges: Vec<(usize, [P3; 2])> = sides
            .chunk_by(|a, b| (a.0, a.1) == (b.0, b.1))
            .filter(|on| !matches!(on, [x, y] if plane(x.2) == plane(y.2)))
            .filter_map(|on| {
                let (i, k) = (on.first()?.2 / 3, on.first()?.2 % 3);
                let t = self.tris.get(i)?;
                Some((i, [corner(&t, k), corner(&t, k + 1)]))
            })
            .collect();
        drop(sides);
        if cancelled() {
            return None;
        }
        let order =
            |x: &(usize, [P3; 2]), y: &(usize, [P3; 2])| x.0.cmp(&y.0).then(x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
        match pool {
            Some(pool) => {
                use rayon::prelude::*;
                pool.install(|| edges.par_sort_by(order));
            }
            None => edges.sort_by(order),
        }
        Some(self.edges.get_or_init(|| edges))
    }

    /// The picture `cam` takes in wireframe: paper, and every edge of what `look` shows, in the colour it gives them (a
    /// tinted element's in its tint, over the rest). A pixel within two of a line picks the element the line is of.
    fn wireframe(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Image {
        let (w, h) = (cam.width.clamp(1, MAX_SIDE) as usize, cam.height.clamp(1, MAX_SIDE) as usize);
        let tints: BTreeMap<Id, Rgb> = tints.iter().copied().collect();
        // Each line as it is drawn, in the order the edges come: its element, its colour and its ends in the picture.
        let mut strokes: Vec<(u32, Rgb, P2, P2)> = Vec::new();
        for tinted in [false, true] {
            for (n, &(i, [a, b])) in self.edges().iter().enumerate() {
                if n % 4096 == 0 && cancelled() {
                    return Image::empty();
                }
                let Some(t) = self.tris.get(i).filter(|t| t.seen_in(look) && tints.contains_key(&t.owner) == tinted) else {
                    continue;
                };
                let color = tints.get(&t.owner).copied().unwrap_or_else(|| t.edge(look, EDGE));
                if let Some((p, q)) = wire_line(cam, look.section_box(), [a, b], (w, h)) {
                    strokes.push((i as u32, color, p, q));
                }
            }
        }
        let mut rgba = vec![255u8; w * h * 4];
        let mut hit = vec![u32::MAX; w * h];
        // Each band draws every line in order and keeps only its own rows: no two bands share a pixel, and the order within a
        // band is the serial one.
        const ROWS: usize = 32;
        let band = |first: usize, rgba: &mut [u8], hit: &mut [u32]| {
            let end = (first + ROWS).min(h);
            for &(i, Rgb(r, g, bl), p, q) in &strokes {
                for (x, y) in wire_pixels(p, q) {
                    for (dx, dy) in (-2..=2).flat_map(|dx| (-2..=2).map(move |dy| (dx, dy))) {
                        let (px, py) = (x + dx, y + dy);
                        if (0..w as i64).contains(&px) && py >= first as i64 && py < end as i64 {
                            let at = (py as usize - first) * w + px as usize;
                            if let Some(slot) = hit.get_mut(at) {
                                *slot = i;
                            }
                            if (dx, dy) == (0, 0)
                                && let Some(px) = rgba.get_mut(4 * at..4 * at + 3)
                            {
                                px.copy_from_slice(&[r, g, bl]);
                            }
                        }
                    }
                }
            }
        };
        let size = w * ROWS;
        if let Some(pool) = (w * h >= POOL_PIXELS && !strokes.is_empty() && h > ROWS).then(render_pool).flatten() {
            use rayon::prelude::*;
            pool.install(|| {
                rgba.par_chunks_mut(4 * size).zip(hit.par_chunks_mut(size)).enumerate().for_each(|(i, (r, h))| {
                    if !cancelled() {
                        band(i * ROWS, r, h);
                    }
                })
            });
        } else {
            for (i, (r, h)) in rgba.chunks_mut(4 * size).zip(hit.chunks_mut(size)).enumerate() {
                band(i * ROWS, r, h);
            }
        }
        if cancelled() {
            return Image::empty();
        }
        Image {
            width: w as u32,
            height: h as u32,
            view_width: w as u32,
            view_height: h as u32,
            rgba,
            hit: Arc::new(hit),
            depth: Arc::new(Vec::new()),
            owners: Arc::new(self.tris.iter().map(|t| t.owner).collect()),
            faces: Arc::clone(&self.faces),
            section_paint: None,
        }
    }

    /// The points of the scans `keep` takes that `clip` keeps, drawn into `depth` and `hit` as dots [`DOT`] wide where they are
    /// nearer than what is there, no more than [`DRAWN`] of them; each pixel's colour, which is none where no scan is kept.
    #[allow(clippy::too_many_arguments)]
    fn dots(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Scan) -> bool,
        plain: bool,
        look: &Look,
        (depth, hit): (&mut [f32], &mut [u32]),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Vec<Rgb> {
        struct Dot {
            x0: i64,
            y0: i64,
            z: f32,
            slot: u32,
            colour: Rgb,
        }
        let kept: Vec<(usize, &Scan)> = self.scans.iter().enumerate().filter(|(_, s)| keep(s)).collect();
        if kept.is_empty() {
            return Vec::new();
        }
        const ROWS: usize = 32;
        let bands = h.div_ceil(ROWS);
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); bands];
        let mut points: Vec<Dot> = Vec::new();
        let step = every(kept.iter().map(|(_, s)| s.points.len()).sum());
        for (n, scan) in kept {
            let slot = (self.tris.len() + n) as u32;
            for (i, p) in scan.points.iter().enumerate().step_by(step) {
                if i % 65536 == 0 && cancelled() {
                    return Vec::new();
                }
                let at = scan.place(*p);
                if cut.is_some_and(|k| !k.holds(at)) {
                    continue;
                }
                let (x, y, z) = cam.project(at);
                if clip.is_some_and(|k| {
                    z > k.near || k.far.is_some_and(|f| z < k.near - f) || x < k.x.0 || x > k.x.1 || y < k.y.0 || y > k.y.1
                }) {
                    continue;
                }
                let Some((x0, y0)) = dot_at((x, y, z), (w, h)) else { continue };
                let colour = scan.colour(i, plain, look);
                let first = y0.max(0) as usize / ROWS;
                let last = ((y0 + DOT as i64 - 1).min(h as i64 - 1).max(0) as usize) / ROWS;
                let index = points.len() as u32;
                points.push(Dot { x0, y0, z: z as f32, slot, colour });
                for bin in bins.iter_mut().take(last + 1).skip(first) {
                    bin.push(index);
                }
            }
        }
        let mut dots = vec![PAPER; w * h];
        // Each band draws every point it holds, in the order the points came in, and keeps only its own rows.
        let band = |first: usize, depth: &mut [f32], hit: &mut [u32], dots: &mut [Rgb]| {
            let end = (first + ROWS).min(h);
            for &n in &bins[first / ROWS] {
                let d = &points[n as usize];
                for py in d.y0.max(first as i64)..(d.y0 + DOT as i64).min(end as i64) {
                    for px in d.x0.max(0)..(d.x0 + DOT as i64).min(w as i64) {
                        let k = (py as usize - first) * w + px as usize;
                        if let (Some(depth), Some(slot), Some(colour)) = (depth.get_mut(k), hit.get_mut(k), dots.get_mut(k))
                            && d.z > *depth
                        {
                            (*depth, *slot, *colour) = (d.z, d.slot, d.colour);
                        }
                    }
                }
            }
        };
        let size = w * ROWS;
        if let Some(pool) = (w * h >= POOL_PIXELS && !points.is_empty() && h > ROWS).then(render_pool).flatten() {
            use rayon::prelude::*;
            pool.install(|| {
                depth.par_chunks_mut(size).zip(hit.par_chunks_mut(size)).zip(dots.par_chunks_mut(size)).enumerate().for_each(
                    |(i, ((d, h), c))| {
                        if !cancelled() {
                            band(i * ROWS, d, h, c);
                        }
                    },
                )
            });
        } else {
            for (i, ((d, h), c)) in depth.chunks_mut(size).zip(hit.chunks_mut(size)).zip(dots.chunks_mut(size)).enumerate() {
                band(i * ROWS, d, h, c);
            }
        }
        dots
    }

    fn picture(&self, cam: &Camera, clip: Option<&Clip>, tints: &[(Id, Rgb)], look: &Look) -> Image {
        self.picture_cancellable(cam, clip, tints, look, &|| false)
    }

    /// [`picture_cancellable`](Self::picture_cancellable) at `scale` of the view's pixels: a [`PictureScale::Half`] picture
    /// keeps the view's logical size in [`Image::view_width`] and [`Image::view_height`], so picking in view pixels maps to
    /// its own.
    pub(crate) fn picture_cancellable_scaled(
        &self,
        cam: &Camera,
        clip: Option<&Clip>,
        tints: &[(Id, Rgb)],
        look: &Look,
        scale: PictureScale,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Image {
        let (view_width, view_height) = (cam.width.max(1), cam.height.max(1));
        let scaled = scale.camera(cam);
        let mut image = self.picture_cancellable(&scaled, clip, tints, look, cancelled);
        if cancelled() {
            return Image::empty();
        }
        image.view_width = view_width;
        image.view_height = view_height;
        image
    }

    pub(crate) fn picture_cancellable(
        &self,
        cam: &Camera,
        clip: Option<&Clip>,
        tints: &[(Id, Rgb)],
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Image {
        if cancelled() {
            return Image::empty();
        }
        // A section's picture is hidden line, whatever the view says.
        let style = if clip.is_some() { VisualStyle::HiddenLine } else { look.style() };
        if style == VisualStyle::Wireframe {
            return self.wireframe(cam, tints, look, cancelled);
        }
        let flat = style != VisualStyle::Shaded;
        let plain = look.is_plain();
        let (w, h) = (cam.width.clamp(1, MAX_SIDE) as usize, cam.height.clamp(1, MAX_SIDE) as usize);
        let (back, right, up) = cam.axes();
        // The side of a face the camera sees: in perspective, the side the eye is on.
        let eye = cam.eye();
        let toward = |p: P3| eye.map_or(back, |e| sub(e, p));
        // Lit from over the viewer's left shoulder; a face turned away from the light keeps 62%.
        let light = unit(add(add(mul(right, -0.35), mul(up, 0.55)), mul(back, 0.75)));
        let lit = |n: P3| 0.62 + 0.38 * dot(n, light).max(0.0);
        let paint = |color: Rgb, k: f64| {
            let c = |v: u8| (f64::from(v) * k).round() as u8;
            Rgb(c(color.0), c(color.1), c(color.2))
        };
        // The colour a surface is shaded in: the view's, unless it gives none.
        let colour = |t: &Tri| if plain { t.color } else { t.surface(look) };
        // A curve's corners are lit by their own normals, and its pixels take the blend of the three;
        // the faces of a section are paper.
        let smooth: &[Option<Arc<[P3; 3]>>] = if flat { &[] } else { &self.smooth };
        // How lit each corner of a curve is: its normals turned to the viewer as its face is.
        let corner_light = |i: usize| {
            let (t, n) = (self.tris.get(i)?, smooth.get(i)?.as_deref()?);
            let face = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            Some(n.map(|n| lit(if dot(face, toward(t.p[0])) < 0.0 { mul(n, -1.0) } else { n })))
        };
        // What the view sees through is drawn over what lies behind it, after the opaque surfaces: the
        // nearest of them at each pixel, where nothing opaque is nearer. (Not in a section's hidden line.)
        let see_through = |t: &Tri| !flat && t.alpha(look) > 0;
        let shown =
            |t: &Tri| ((plain || t.seen_in(look)) && look.forms_show(t.vis, false)) && !(clip.is_some() && self.masses.contains(&t.owner));
        let mut depth = vec![f32::NEG_INFINITY; w * h];
        let mut hit = vec![u32::MAX; w * h];
        let mut curve_lit = vec![0.0; w * h];
        let opaque = |t: &Tri| shown(t) && !see_through(t);
        // A 3D view's section box keeps what lies inside it; a section has its own clip.
        let cut = look.section_box().filter(|_| clip.is_none()).map(|b| Boxed::new(cam, b));
        let cut = cut.as_ref();
        self.raster_cancellable((cam, clip, cut), (w, h), opaque, None, &corner_light, (&mut depth, &mut hit, &mut curve_lit), cancelled);
        if cancelled() {
            return Image::empty();
        }
        // The view's edges, silhouettes and ambient shadows, from the opaque surfaces' depths before a scan's dots are in them;
        // a section's picture draws as ever. Hidden Line draws its edges whatever the view says.
        let display = if clip.is_some() { DisplayOptions::default() } else { look.display() };
        let shadows = display.ambient_shadows.then(|| ambient(&depth, (w, h), cam, cancelled));
        let outlined = (display.silhouette > 0).then(|| {
            let plane = |k: usize| hit.get(k).and_then(|t| self.planes.get(*t as usize)).map(|p| *p as usize);
            outlines(&depth, &plane, (w, h), cam, display.silhouette.min(MAX_SILHOUETTE), cancelled)
        });
        if cancelled() {
            return Image::empty();
        }
        let edges = display.edges || flat;
        // The scans' points, each a dot in its colour where nothing opaque is nearer; in a section's picture, those between its
        // line and its far clip. A pixel a point shows holds its scan's slot, after the triangles', and the point's colour.
        let first = self.tris.len();
        let dots = self.dots((cam, clip, cut), (w, h), |s| plain || look.shows(s.owner), plain, look, (&mut depth, &mut hit), cancelled);
        if cancelled() {
            return Image::empty();
        }
        // Only a picture with something in it to see through needs the second pass, and its buffers.
        let through_any = self.tris.par_any_unplaced(|t| shown(&t) && see_through(&t));
        let (mut seen, mut seen_lit, mut near) = (Vec::new(), Vec::new(), Vec::new());
        if through_any {
            near = vec![f32::NEG_INFINITY; w * h];
            (seen, seen_lit) = (vec![u32::MAX; w * h], vec![0.0; w * h]);
            let clear = |t: &Tri| shown(t) && see_through(t);
            self.raster((cam, clip, cut), (w, h), clear, Some(&depth), &corner_light, (&mut near, &mut seen, &mut seen_lit));
        }
        // How lit a triangle is, as its face turns to the light; and its flat colour, which a section's is the paper's: worked out
        // for the pixels that show it, not for every triangle of a big scene.
        let lit_of = |t: &Tri| {
            let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            let l = lit(if dot(n, toward(t.p[0])) < 0.0 { mul(n, -1.0) } else { n });
            (l, if flat { PAPER } else { paint(colour(t), l) })
        };
        // A textured triangle's colour at pixel `k`, where its surface lies `z` toward the camera: the texture at that point of
        // its plane, for a pixel's width of it. None for any other, or where the view colours it its own way, or in a section.
        let texturing = !flat && self.skins.iter().any(Option::is_some);
        let foot = 1.0 / cam.scale;
        let textured = |t: usize, k: usize, z: f32| -> Option<Rgb> {
            if !texturing {
                return None;
            }
            let tri = self.tris.get(t)?;
            let sampler = self.skins.get(tri.texture() as usize)?.as_ref()?;
            if !plain && colour(&tri) != tri.color {
                return None;
            }
            let [ox, oy, turn] = self.frames.get(&tri.owner).copied().unwrap_or([0.0, 0.0, 0.0]);
            let [across, up, n] = basis(&tri, turn);
            let (x, y) = ((k % w) as f64 + 0.5, (k / w) as f64 + 0.5);
            let at = cam.point_at((x, y), f64::from(z));
            // A ground's pattern starts where a plan's does; a wall's or a roof's is anchored to the world.
            let p = if n[2] > PAVED { [at[0] - ox, at[1] - oy, at[2]] } else { at };
            Some(sampler.at(dot(p, across), dot(p, up), foot))
        };
        // What triangle `t` shows at pixel `k`, whose surface is `depths` there: a curve's, the blend of its corners' lighting; a
        // flat face's, its own shade; a texture's colour lit as the face is.
        let shaded = |t: usize, k: usize, curve: &[f32], depths: &[f32]| {
            let tri = self.tris.get(t)?;
            let corners = curve.get(k).filter(|_| smooth.get(t).is_some_and(Option::is_some));
            let skin = textured(t, k, depths.get(k).copied().unwrap_or_default());
            Some(match (skin, corners) {
                (Some(c), Some(l)) => paint(c, f64::from(*l)),
                (Some(c), None) => paint(c, lit_of(&tri).0),
                (None, Some(l)) => paint(colour(&tri), f64::from(*l)),
                (None, None) => lit_of(&tri).1,
            })
        };
        let tints: BTreeMap<Id, Rgb> = tints.iter().copied().collect();
        let tri = |k: usize| hit.get(k).map(|&t| t as usize).filter(|t| *t < self.tris.len());
        let through = |k: usize| seen.get(k).map(|&t| t as usize).filter(|t| *t < self.tris.len());
        let plane = |k: usize| tri(k).and_then(|t| self.planes.get(t)).map(|p| *p as usize);
        // The scan a point at pixel `k` is of, and its colour.
        let dot = |k: usize| {
            let scan = self.scans.get((*hit.get(k)? as usize).checked_sub(first)?)?;
            Some((scan.owner, *dots.get(k)?))
        };
        let pixel = |k: usize, tints: &BTreeMap<Id, Rgb>| {
            // A surface's edge is where it meets another surface or nothing; a point is not one.
            let outline = outlined.as_ref().is_some_and(|o| o.get(k) == Some(&true));
            let edge = dot(k).is_none() && (outline || (edges && edge_at(k, (w, h), &plane, &|n| dot(n).is_some())));
            let owner_at = |k: usize| tri(k).and_then(|t| self.tris.get(t)).map(|t| t.owner);
            let tint = owner_at(k).and_then(|o| tints.get(&o));
            // An edge is drawn in the colour the view gives the edges of what it bounds.
            let edge_of =
                || [k, k + 1, k + w].into_iter().find_map(|k| tri(k).and_then(|t| self.tris.get(t))).map_or(EDGE, |t| t.edge(look, EDGE));
            let c = match (edge, dot(k), tri(k).and_then(|t| shaded(t, k, &curve_lit, &depth))) {
                (_, Some((owner, c)), _) => tints.get(&owner).map_or(c, |t| mix(c, *t)),
                (true, ..) => tint.copied().unwrap_or_else(edge_of),
                (false, _, Some(s)) => {
                    let s = shadows.as_ref().and_then(|v| v.get(k)).map_or(s, |l| paint(s, f64::from(*l)));
                    tint.map_or(s, |c| mix(s, *c))
                }
                (false, _, None) => PAPER,
            };
            // Over it, the nearest surface seen through, as much of it as the view lets show (and a
            // tinted one always a little, or selecting it would show nothing).
            let c = match through(k)
                .and_then(|t| Some((shaded(t, k, &seen_lit, &near)?, self.tris.get(t)?.owner, self.tris.get(t)?.alpha(look))))
            {
                Some((s, owner, alpha)) => {
                    let tint = tints.get(&owner);
                    let weight = 1.0 - f64::from(alpha) / 100.0;
                    blend(c, tint.map_or(s, |c| mix(s, *c)), if tint.is_some() { weight.max(0.35) } else { weight })
                }
                None => c,
            };
            [c.0, c.1, c.2, 255]
        };
        let mut rgba = vec![0; w * h * 4];
        let fill = |offset: usize, bytes: &mut [u8]| {
            if cancelled() {
                return;
            }
            for (i, out) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                out.copy_from_slice(&pixel(offset + i, &tints));
            }
        };
        if let Some(pool) = (w * h >= POOL_PIXELS).then(render_pool).flatten() {
            use rayon::prelude::*;
            const PIXELS: usize = 8192;
            pool.install(|| rgba.par_chunks_mut(4 * PIXELS).enumerate().for_each(|(i, out)| fill(i * PIXELS, out)));
        } else {
            fill(0, &mut rgba);
        }

        // Sections are opaque hidden-line pictures, including glass. Retain only their
        // untinted paint and edge mask; picking already retains ownership. No scene is held.
        let section_paint = clip.map(|_| {
            let base = if tints.is_empty() {
                rgba.clone()
            } else {
                let empty = BTreeMap::new();
                per_pixel((w, h), [0u8; 4], &|k| pixel(k, &empty), cancelled).into_iter().flatten().collect()
            };
            let edges = per_pixel((w, h), false, &|k| dot(k).is_none() && edge_at(k, (w, h), &plane, &|n| dot(n).is_some()), cancelled);
            SectionPaint { base, edges }
        });
        if cancelled() {
            return Image::empty();
        }

        // What a pixel shows, for picking: a surface seen through is the one in front.
        if through_any {
            hit = hit.iter().zip(&seen).map(|(h, s)| if *s == u32::MAX { *h } else { *s }).collect();
        }
        let mut owners: Vec<Id> = self.tris.par_map_unplaced(|_, t| t.owner);
        owners.extend(self.scans.iter().map(|s| s.owner));
        // Over it, each level's plane outlined where nothing nearer hides it (not in a section's picture,
        // which draws its own), picked as the level.
        // Unselected, the two edges nearer the camera are left out, as in Revit; selected, all four.
        // Its head goes past the far edges' right end: its name lettered, all of it picking the level.
        if clip.is_none() {
            // The level's lines and the fill of its head, in the order they are drawn: a band applies them all, and keeps its
            // own rows, so the picture is the serial one.
            enum Action {
                Line { a: (f64, f64, f64), b: (f64, f64, f64), wide: u8, slot: u32, color: Rgb },
                Ring { ring: Vec<P2>, slot: u32, z: f64, slack: f64, x: (usize, usize), y: (usize, usize) },
            }
            let color = |id: Id| (plain || look.shows(id)).then(|| tints.get(&id).map_or((look.edge(id, DATUM), false), |c| (*c, true)));
            // A section box leaves out a level whose plane is above or below it, and cuts the rest to its sides.
            let levels = cut.map_or_else(|| self.levels.clone(), |k| levels_in(&self.levels, (k.lo, k.hi)));
            let mut actions: Vec<Action> = Vec::new();
            for marks in level_marks(&levels, cam, &color) {
                let (c, slot) = (marks.color, owners.len() as u32);
                owners.push(marks.id);
                for ([a, b], wide) in &marks.lines {
                    actions.push(Action::Line { a: cam.project(*a), b: cam.project(*b), wide: *wide, slot, color: c });
                }
                // The rest of the head picks the level too, unpainted: where all of it is in front of the eye.
                let ring: Vec<P2> = marks.head.iter().map(|p| cam.project(*p)).map(|(x, y, _)| P2(x, y)).collect();
                if !ring.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
                    continue;
                }
                let z = marks.head.iter().map(|p| cam.project(*p).2).sum::<f64>() / 4.0;
                let slack = cam.slack(1.5, z);
                let (lo, hi) = ring.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
                    (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
                });
                let x0 = lo.0.max(0.0).floor() as usize;
                let x1 = hi.0.min(w as f64 - 1.0).max(0.0) as usize;
                let y0 = lo.1.max(0.0).floor() as usize;
                let y1 = hi.1.min(h as f64 - 1.0).max(0.0) as usize;
                actions.push(Action::Ring {
                    ring,
                    slot,
                    z,
                    slack,
                    x: (x0, x1.min(x0.saturating_add(4 * MAX_SIDE as usize))),
                    y: (y0, y1.min(y0.saturating_add(4 * MAX_SIDE as usize))),
                });
            }
            const ROWS: usize = 32;
            let band = |first: usize, rgba: &mut [u8], hit: &mut [u32]| {
                let end = (first + ROWS).min(h);
                for action in &actions {
                    match action {
                        Action::Line { a, b, wide, slot, color } => {
                            let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil();
                            if !steps.is_finite() || steps > 4.0 * MAX_SIDE as f64 {
                                continue;
                            }
                            let steps = steps.max(1.0) as usize;
                            for i in 0..=steps {
                                let t = i as f64 / steps as f64;
                                let (x, y, z) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
                                let offsets: &[(f64, f64)] =
                                    if *wide > 1 { &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] } else { &[(0.5, 0.5)] };
                                for &(dx, dy) in offsets {
                                    let (px, py) = ((x - 0.5 + dx).floor(), (y - 0.5 + dy).floor());
                                    if px < 0.0 || py < first as f64 || py >= end as f64 || px >= w as f64 {
                                        continue;
                                    }
                                    let k = (py as usize - first) * w + px as usize;
                                    if depth.get(py as usize * w + px as usize).is_some_and(|d| f64::from(*d) <= z + cam.slack(1.5, z)) {
                                        rgba[4 * k..4 * k + 3].copy_from_slice(&[color.0, color.1, color.2]);
                                        hit[k] = *slot;
                                    }
                                }
                            }
                        }
                        Action::Ring { ring, slot, z, slack, x, y } => {
                            for py in y.0.max(first)..=y.1.min(end - 1) {
                                for px in x.0..=x.1 {
                                    let k = py * w + px;
                                    if geom::contains(ring, P2(px as f64 + 0.5, py as f64 + 0.5))
                                        && depth.get(k).is_some_and(|d| f64::from(*d) <= z + slack)
                                    {
                                        hit[k - first * w] = *slot;
                                    }
                                }
                            }
                        }
                    }
                }
            };
            let size = w * ROWS;
            if let Some(pool) = (w * h >= POOL_PIXELS && !actions.is_empty() && h > ROWS).then(render_pool).flatten() {
                use rayon::prelude::*;
                pool.install(|| {
                    rgba.par_chunks_mut(4 * size).zip(hit.par_chunks_mut(size)).enumerate().for_each(|(i, (r, h))| {
                        if !cancelled() {
                            band(i * ROWS, r, h);
                        }
                    })
                });
            } else {
                for (i, (r, h)) in rgba.chunks_mut(4 * size).zip(hit.chunks_mut(size)).enumerate() {
                    band(i * ROWS, r, h);
                }
            }
        }
        if cancelled() {
            return Image::empty();
        }
        Image {
            width: w as u32,
            height: h as u32,
            view_width: w as u32,
            view_height: h as u32,
            rgba,
            hit: Arc::new(hit),
            depth: Arc::new(depth),
            owners: Arc::new(owners),
            faces: Arc::clone(&self.faces),
            section_paint: section_paint.map(Arc::new),
        }
    }
}

/// Each of `levels`' heads as `cam` sees it: see [`LevelHead`].
fn heads(levels: &[(Id, String, [P3; 4])], cam: &Camera) -> Vec<LevelHead> {
    let px = 1.0 / cam.scale.max(1e-9);
    levels
        .iter()
        .map(|(id, name, c)| {
            let near = nearest(cam, c);
            let (far, sides) = (c[(near + 2) % 4], [c[(near + 1) % 4], c[(near + 3) % 4]]);
            // The far edges' outer ends: the one further right.
            let end = if cam.project(sides[0]).0 >= cam.project(sides[1]).0 { sides[0] } else { sides[1] };
            let d = unit(sub(end, far));
            let (w, h) = (f64::from(crate::font::width(name, HEAD_TEXT) + 2.0 * HEAD_PAD) * px, f64::from(HEAD_TEXT + 2.0 * HEAD_PAD) * px);
            let foot = add(end, mul(d, 2.0 * f64::from(HEAD_PAD) * px));
            let up = [0.0, 0.0, h];
            let corners = [foot, add(foot, mul(d, w)), add(add(foot, mul(d, w)), up), add(foot, up)];
            LevelHead { level: *id, name: name.clone(), corners }
        })
        .collect()
}

/// What a 3D picture draws over the surfaces for one level: its plane's edges and its head's lettering, as segments in `color`
/// and how many pixels wide (1 or 2), and its head's corners, all of which picks the level.
pub struct LevelMarks {
    pub id: Id,
    pub color: Rgb,
    pub lines: Vec<([P3; 2], u8)>,
    pub head: [P3; 4],
}

/// The marks of each of `levels` that `color` gives a colour (and whether it is selected: all four edges, not the far two).
/// Unselected, the two edges nearer the camera are left out, as in Revit. The head goes past the far edges' right end:
/// its name lettered.
fn level_marks(levels: &[(Id, String, [P3; 4])], cam: &Camera, color: &dyn Fn(Id) -> Option<(Rgb, bool)>) -> Vec<LevelMarks> {
    let mut marks = Vec::new();
    for ((id, _, corners), head) in levels.iter().zip(heads(levels, cam)) {
        let Some((color, selected)) = color(*id) else { continue };
        let near = nearest(cam, corners);
        let mut lines = Vec::new();
        for (i, (a, b)) in corners.iter().zip(corners.iter().cycle().skip(1)).enumerate() {
            if (selected || (i != near && (i + 1) % 4 != near))
                && let Some(seen) = cam.in_front(*a, *b)
            {
                lines.push((seen, 2));
            }
        }
        let [foot, along, ..] = head.corners;
        let (d, px) = (unit(sub(along, foot)), 1.0 / cam.scale.max(1e-9));
        let height = f64::from(HEAD_TEXT + 2.0 * HEAD_PAD);
        let to3 = |(x, y): (f32, f32)| add(add(foot, mul(d, f64::from(x) * px)), [0.0, 0.0, (height - f64::from(y)) * px]);
        for stroke in crate::font::strokes(&head.name, HEAD_PAD, HEAD_PAD + HEAD_TEXT, HEAD_TEXT) {
            for seg in stroke.windows(2) {
                if let [a, b] = seg
                    && let Some(seen) = cam.in_front(to3(*a), to3(*b))
                {
                    lines.push((seen, 1));
                }
            }
        }
        marks.push(LevelMarks { id: *id, color, lines, head: head.corners });
    }
    marks
}

/// Which of a level plane's `corners` is nearest the camera: the two edges from it are its near ones.
fn nearest(cam: &Camera, corners: &[P3; 4]) -> usize {
    (0..4).max_by(|a, b| cam.project(corners[*a]).2.total_cmp(&cam.project(corners[*b]).2)).unwrap_or(0)
}

/// The pixels of a `w` x `h` picture a line from `a` to `b` (each a pixel and its nearness)
/// covers, `wide` (1 or 2) px wide, where nothing in `depth` lies more than `slack` gives (for its nearness) nearer: each to `paint`.
fn outline(
    (a, b): ((f64, f64, f64), (f64, f64, f64)),
    (w, h): (usize, usize),
    wide: u8,
    slack: &dyn Fn(f64) -> f64,
    depth: &[f32],
    mut paint: impl FnMut(usize),
) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil();
    if !steps.is_finite() || steps > 4.0 * MAX_SIDE as f64 {
        return;
    }
    let steps = steps.max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let (x, y, z) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        let offsets: &[(f64, f64)] = if wide > 1 { &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] } else { &[(0.5, 0.5)] };
        for &(dx, dy) in offsets {
            let (px, py) = ((x - 0.5 + dx).floor(), (y - 0.5 + dy).floor());
            if px < 0.0 || py < 0.0 || px >= w as f64 || py >= h as f64 {
                continue;
            }
            let k = py as usize * w + px as usize;
            if depth.get(k).is_some_and(|d| f64::from(*d) <= z + slack(z)) {
                paint(k);
            }
        }
    }
}

/// What a section's or an elevation's picture keeps: what lies beyond its plane, depths (toward
/// the camera) below `near`, and no more than `far` past it; between pixel columns `x.0` and `x.1`,
/// and rows `y.0` and `y.1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub near: f64,
    pub far: Option<f64>,
    pub x: (f64, f64),
    pub y: (f64, f64),
}

/// How a card draws a section's or an elevation's picture, taken through `cam` (which looks level) and cut by `clip`: the camera
/// that sees its scene turned by [`Scene::turned`] (`pivot` to the origin, `-cam.azimuth` degrees) the same, looking along
/// the model's x axis, and `clip` as a box in the turned model, which a card cuts each pixel to as it cuts a section box. The
/// box keeps what the clip keeps: depth along the view between the line and the far clip, and the crop's columns and rows at
/// the scale of the view.
pub fn card_view(cam: &Camera, clip: &Clip, pivot: P3) -> (Camera, (P3, P3)) {
    // Past this a box is as good as none, and stays a number a card's floats hold.
    const ALL: f64 = 1e12;
    // The target turned as the scene is, about `pivot`, by the camera's azimuth back.
    let (sin, cos) = (-cam.azimuth).to_radians().sin_cos();
    let d = sub(cam.target, pivot);
    let t = [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos, d[2]];
    let turned = Camera { azimuth: 0.0, target: t, ..*cam };
    let k = 1.0 / cam.scale.max(1e-12);
    let (w, h) = (f64::from(cam.width) / 2.0, f64::from(cam.height) / 2.0);
    let bound = |v: f64| v.clamp(-ALL, ALL);
    // Looking along x from +x: back is +x, right +y, up +z; each from the target.
    let depth = (bound(t[0] + clip.far.map_or(f64::NEG_INFINITY, |f| clip.near - f)), bound(t[0] + clip.near));
    let across = (bound(t[1] + (clip.x.0 - w) * k), bound(t[1] + (clip.x.1 - w) * k));
    let high = (bound(t[2] + (h - clip.y.1) * k), bound(t[2] + (h - clip.y.0) * k));
    (turned, ([depth.0, across.0, high.0], [depth.1, across.1, high.1]))
}

/// A 3D view's section box as `cam` sees it: what of a pixel's depth, or of the model, it keeps. In a parallel view, the
/// model point a pixel shows at a depth is the same sum for every pixel; in perspective, that sum gives the point on the plane
/// through the target, and the point is along the line from the eye through it.
pub(crate) struct Boxed {
    lo: P3,
    hi: P3,
    /// The model point at pixel (0, 0) at depth 0, and how far it moves for a pixel across, a pixel down and a mm nearer.
    o: P3,
    dx: P3,
    dy: P3,
    dz: P3,
    /// In perspective, the eye and how far it is from the target.
    eye: Option<(P3, f64)>,
}

impl Boxed {
    fn new(cam: &Camera, (lo, hi): (P3, P3)) -> Boxed {
        let (back, right, up) = cam.axes();
        let k = 1.0 / cam.scale.max(1e-12);
        let (w, h) = (f64::from(cam.width) / 2.0, f64::from(cam.height) / 2.0);
        let o = add(cam.target, sub(mul(up, h * k), mul(right, w * k)));
        Boxed { lo, hi, o, dx: mul(right, k), dy: mul(up, -k), dz: back, eye: cam.eye().zip(cam.eye_distance()) }
    }

    /// Whether model point `p` lies in the box.
    fn holds(&self, p: P3) -> bool {
        (0..3).all(|i| p[i] >= self.lo[i] && p[i] <= self.hi[i])
    }

    /// Whether what pixel `(x, y)` shows at depth `z` lies in the box.
    fn keeps(&self, x: f64, y: f64, z: f64) -> bool {
        match self.eye {
            None => self.holds(std::array::from_fn(|i| self.o[i] + self.dx[i] * x + self.dy[i] * y + self.dz[i] * z)),
            Some((eye, d)) => {
                let k = d / (z + d);
                self.holds(std::array::from_fn(|i| eye[i] + (self.o[i] + self.dx[i] * x + self.dy[i] * y - eye[i]) * k))
            }
        }
    }

    /// Whether triangle `t` lies wholly outside one of the box's planes, so none of it is kept.
    fn misses(&self, t: &Tri) -> bool {
        self.misses_corners(&t.p)
    }

    /// Whether the triangle with these corners lies wholly outside one of the box's planes.
    fn misses_corners(&self, corners: &[P3; 3]) -> bool {
        (0..3).any(|i| corners.iter().all(|p| p[i] < self.lo[i]) || corners.iter().all(|p| p[i] > self.hi[i]))
    }
}

/// What a section box from `lo` to `hi` keeps of `levels`: those whose plane lies within its height, cut to its sides.
fn levels_in(levels: &[(Id, String, [P3; 4])], (lo, hi): (P3, P3)) -> Vec<(Id, String, [P3; 4])> {
    levels
        .iter()
        .filter(|(.., c)| (lo[2]..=hi[2]).contains(&c[0][2]))
        .map(|(id, name, c)| (*id, name.clone(), c.map(|p| [p[0].clamp(lo[0], hi[0]), p[1].clamp(lo[1], hi[1]), p[2]])))
        .collect()
}

/// The middle of each face of section box `(lo, hi)`, where its grips are: west, east, south, north, bottom and top.
pub fn box_grips((lo, hi): (P3, P3)) -> [P3; 6] {
    let mid: P3 = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
    std::array::from_fn(|k| {
        let mut p = mid;
        p[k / 2] = if k.is_multiple_of(2) { lo[k / 2] } else { hi[k / 2] };
        p
    })
}

/// The twelve edges of section box `(lo, hi)`.
pub fn box_edges((lo, hi): (P3, P3)) -> Vec<[P3; 2]> {
    let corner = |n: usize| -> P3 { std::array::from_fn(|i| if n >> i & 1 == 0 { lo[i] } else { hi[i] }) };
    (0..8).flat_map(|n| (0..3).filter(move |i| n >> i & 1 == 0).map(move |i| [corner(n), corner(n | 1 << i)])).collect()
}

/// Section box `b` with face `k` (as [`box_grips`] orders them) moved `by` mm along its axis, to 10 mm, stopping
/// [`MIN_SECTION_BOX`](crate::model::MIN_SECTION_BOX) short of the face across from it.
pub fn move_box_face((mut lo, mut hi): (P3, P3), k: usize, by: f64) -> (P3, P3) {
    let (i, gap) = (k / 2 % 3, crate::model::MIN_SECTION_BOX);
    let round = |v: f64| (v / 10.0).round() * 10.0;
    if by.is_finite() {
        if k.is_multiple_of(2) {
            lo[i] = round(lo[i] + by).min(hi[i] - gap);
        } else {
            hi[i] = round(hi[i] + by).max(lo[i] + gap);
        }
    }
    (lo, hi)
}

/// What a wireframe draws of the edge from `a` to `b` in a picture of `(w, h)` pixels: its ends in the picture, what lies
/// outside the section box, behind the eye and off the picture cut away.
fn wire_line(cam: &Camera, section_box: Option<(P3, P3)>, [a, b]: [P3; 2], (w, h): (usize, usize)) -> Option<(P2, P2)> {
    let [a, b] = section_box.map_or(Some([a, b]), |bx| within(a, b, bx))?;
    let [a, b] = cam.in_front(a, b)?;
    let (pa, pb) = (cam.project(a), cam.project(b));
    if ![pa.0, pa.1, pb.0, pb.1].iter().all(|x| x.is_finite()) {
        return None;
    }
    clip(P2(pa.0, pa.1), P2(pb.0, pb.1), P2(0.0, 0.0), P2(w as f64, h as f64))
}

/// The pixels a wireframe's line from `p` to `q` steps through, a step no longer than a pixel. The card's `fs_wire` takes the
/// same steps.
fn wire_pixels(p: P2, q: P2) -> impl Iterator<Item = (i64, i64)> {
    let steps = (p.dist(q).ceil() as usize).max(1);
    (0..=steps).map(move |k| {
        let t = k as f64 / steps as f64;
        ((p.0 + (q.0 - p.0) * t).floor() as i64, (p.1 + (q.1 - p.1) * t).floor() as i64)
    })
}

/// What of the line from `a` to `b` lies within the box from `lo` to `hi`, if any (Liang and Barsky's clipping).
fn within(a: P3, b: P3, (lo, hi): (P3, P3)) -> Option<[P3; 2]> {
    let d = sub(b, a);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for i in 0..3 {
        for (p, q) in [(-d[i], a[i] - lo[i]), (d[i], hi[i] - a[i])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
    }
    (t0 <= t1).then(|| [add(a, mul(d, t0)), add(a, mul(d, t1))])
}

/// Where `pts` lie as `cam` looks at them: the point in their middle, and how far they spread
/// across the picture and up it, mm.
fn extent(cam: &Camera, pts: &[P3]) -> Option<(P3, f64, f64)> {
    extent_of(cam, || pts.iter().copied())
}

/// [`extent`] of the points `pts` gives, each time it is asked the same, so a big scene's are never all held at once.
fn extent_of<I: Iterator<Item = P3>>(cam: &Camera, pts: impl Fn() -> I) -> Option<(P3, f64, f64)> {
    let mut all = pts();
    let first = all.next()?;
    let (lo, hi) = std::iter::once(first).chain(all).fold((first, first), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])])
    });
    let middle = mul(add(lo, hi), 0.5);
    let (_, right, up) = cam.axes();
    let (mut x, mut y) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
    for p in pts() {
        let d = sub(p, middle);
        let (px, py) = (dot(d, right), dot(d, up));
        (x, y) = ((x.0.min(px), x.1.max(px)), (y.0.min(py), y.1.max(py)));
    }
    Some((add(middle, add(mul(right, (x.0 + x.1) / 2.0), mul(up, (y.0 + y.1) / 2.0))), x.1 - x.0, y.1 - y.0))
}

/// The whole model from `azimuth` and `elevation` at `scale` px per mm: the picture as large as
/// that makes it (up to [`MAX_SIDE`] a side), `room` px clear around it. A 3D view on a sheet.
pub fn camera(m: &Model, azimuth: f64, elevation: f64, scale: f64, room: f64) -> Camera {
    camera_in(m, azimuth, elevation, scale, room, &Look::default())
}

/// [`camera`] for what `look` shows of the model.
pub fn camera_in(m: &Model, azimuth: f64, elevation: f64, scale: f64, room: f64, look: &Look) -> Camera {
    let mut cam = Camera { azimuth, elevation: elevation.clamp(-89.0, 89.0), scale, target: [0.0; 3], width: 1, height: 1, lens: None };
    let pts: Vec<P3> = solids(m).iter().filter(|s| look.shows(s.owner())).flat_map(Solid::corners).collect();
    if let Some((target, w, h)) = extent(&cam, &pts) {
        let side = |d: f64| (d * scale + 2.0 * room).ceil().clamp(1.0, f64::from(MAX_SIDE)) as u32;
        (cam.target, cam.width, cam.height) = (target, side(w), side(h));
    }
    cam
}

/// The camera view `v` is drawn through, as large as [`camera_in`] fits it at `scale` and `room` px clear: from the view's
/// own eye and target through its lens when it has a camera (Revit's Camera tool), else fitted over the model as the default
/// 3D view is. A camera view on a sheet keeps the picture the fit gives, so it fills its frame the same way.
pub fn camera_of(m: &Model, v: &crate::model::View3D, scale: f64, room: f64, look: &Look) -> Camera {
    let fitted = camera_in(m, v.azimuth, v.elevation, scale, room, look);
    placed_camera(v, fitted.width, fitted.height).unwrap_or(fitted)
}

/// A stored perspective camera or parallel framing at the requested viewport dimensions.
pub fn placed_camera(v: &crate::model::View3D, width: u32, height: u32) -> Option<Camera> {
    match (v.camera, v.lens(), v.parallel_frame) {
        (Some(cam), Some(lens), _) => Some(Camera::at(cam.eye, cam.target, lens, width, height)),
        (_, None, Some(frame)) => Some(Camera {
            azimuth: v.azimuth,
            elevation: v.elevation,
            scale: f64::from(height.max(1)) / frame.height,
            target: frame.target,
            width,
            height,
            lens: None,
        }),
        _ => None,
    }
}

/// Each element's top over plan point `p`: the highest top of its solids standing over it.
pub(crate) fn tops_at(m: &Model, p: P2) -> BTreeMap<Id, f64> {
    let mut tops = BTreeMap::new();
    for s in solids(m).iter().filter(|s| s.over(p)) {
        let z = s.z_at(p).1;
        let top = tops.entry(s.owner()).or_insert(z);
        *top = f64::max(*top, z);
    }
    tops
}

/// Each pixel's value from `at`, over all `w * h` of them: on the render pool for a big picture.
fn per_pixel<T: Copy + Send + Sync>(
    (w, h): (usize, usize),
    empty: T,
    at: &(dyn Fn(usize) -> T + Sync),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<T> {
    let mut out = vec![empty; w * h];
    let fill = |offset: usize, out: &mut [T]| {
        if cancelled() {
            return;
        }
        out.iter_mut().enumerate().for_each(|(i, o)| *o = at(offset + i));
    };
    if let Some(pool) = (w * h >= POOL_PIXELS).then(render_pool).flatten() {
        use rayon::prelude::*;
        const PIXELS: usize = 8192;
        pool.install(|| out.par_chunks_mut(PIXELS).enumerate().for_each(|(i, o)| fill(i * PIXELS, o)));
    } else {
        fill(0, &mut out);
    }
    out
}

/// How lit each pixel of a picture is under ambient shadows (1 for not at all), from its `depth`: nearness as `cam` projects
/// it, nothing negative infinity. A pixel the surfaces round it rise toward the eye from, on both sides, is in a corner, and as
/// dark as they rise, in pixels' worth of depth a pixel across. Over a plane the depth runs straight, so the pixels across from
/// each other are as near on average as the one between them: a flat face takes no shadow, nor does an edge that stands out.
fn ambient(depth: &[f32], (w, h): (usize, usize), cam: &Camera, cancelled: &(dyn Fn() -> bool + Sync)) -> Vec<f32> {
    let at = |x: i64, y: i64| -> Option<f64> {
        let inside = x >= 0 && y >= 0 && x < w as i64 && y < h as i64;
        inside.then(|| depth.get(y as usize * w + x as usize)).flatten().map(|d| f64::from(*d)).filter(|d| d.is_finite())
    };
    per_pixel(
        (w, h),
        1.0,
        &|k| {
            let (x, y) = ((k % w) as i64, (k / w) as i64);
            let Some(z) = at(x, y) else { return 1.0 };
            let px = cam.slack(1.0, z);
            let (mut sum, mut n) = (0.0, 0.0);
            for (dx, dy) in AMBIENT.map(|(dx, dy)| (i64::from(dx), i64::from(dy))) {
                let (Some(a), Some(b)) = (at(x + dx, y + dy), at(x - dx, y - dy)) else { continue };
                let unit = px * ((dx * dx + dy * dy) as f64).sqrt();
                if !unit.is_finite() || unit <= 0.0 || (a - z).abs() > AMBIENT_REACH * unit || (b - z).abs() > AMBIENT_REACH * unit {
                    continue;
                }
                sum += ((a + b) / 2.0 - z) / unit;
                n += 1.0;
            }
            if n == 0.0 { 1.0 } else { (1.0 - AMBIENT_DARK * (sum / n).clamp(0.0, 1.0)) as f32 }
        },
        cancelled,
    )
}

/// Where a picture draws a silhouette `width` px wide, from its `depth` (as [`ambient`] reads it) and the `plane` each pixel
/// shows: wherever two neighbouring pixels are one on a surface and one on nothing, or on two surfaces [`OUTLINE_GAP`] pixels'
/// worth apart in depth, each pixel whose square `width + 1` across (from `width / 2` before it) holds both is outlined. So a
/// straight outline is `width` px wide, about the line between what stands in front and what is behind.
fn outlines(
    depth: &[f32],
    plane: &(dyn Fn(usize) -> Option<usize> + Sync),
    (w, h): (usize, usize),
    cam: &Camera,
    width: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<bool> {
    let near = |k: usize| depth.get(k).copied().filter(|d| d.is_finite());
    let gap = |k: usize, n: usize| match (near(k), near(n)) {
        (Some(a), Some(b)) => plane(k) != plane(n) && f64::from((a - b).abs()) > cam.slack(OUTLINE_GAP, f64::from(a.max(b))),
        (a, b) => a.is_some() != b.is_some(),
    };
    let across: Vec<bool> = per_pixel((w, h), false, &|k| k % w + 1 < w && gap(k, k + 1), cancelled);
    let down: Vec<bool> = per_pixel((w, h), false, &|k| k / w + 1 < h && gap(k, k + w), cancelled);
    // Whether `mask` holds anywhere `lo..=hi` from each pixel, along a row or down a column.
    let spread = |mask: &[bool], (lo, hi): (i64, i64), along: bool| -> Vec<bool> {
        per_pixel(
            (w, h),
            false,
            &|k| {
                let (x, y) = ((k % w) as i64, (k / w) as i64);
                (lo..=hi).any(|d| {
                    let (qx, qy) = if along { (x + d, y) } else { (x, y + d) };
                    qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 && mask.get(qy as usize * w + qx as usize) == Some(&true)
                })
            },
            cancelled,
        )
    };
    let (a, b) = (i64::from(width / 2), i64::from(width - width / 2));
    let across = spread(&spread(&across, (-a, b - 1), true), (-a, b), false);
    let down = spread(&spread(&down, (-a, b), true), (-a, b - 1), false);
    per_pixel((w, h), false, &|k| across[k] || down[k], cancelled)
}

/// Whether pixel `k` of a `w` by `h` picture is on an edge, as each pixel's `plane` (none: nothing there) and whether a scan's
/// point is drawn there (`dot`, never an edge's neighbour) say: where its plane changes to the pixel's right or below it. And a
/// surface two pixels across between others (a face seen nearly edge on, a door leaf's top under its head) is edge throughout:
/// otherwise its own colour shows between its two lines a pixel here and there, as a broken line. `gpu.wgsl`'s `edge_at` is
/// the same rule.
fn edge_at(k: usize, (w, h): (usize, usize), plane: &dyn Fn(usize) -> Option<usize>, dot: &dyn Fn(usize) -> bool) -> bool {
    let (px, py) = (k % w, k / w);
    let here = plane(k);
    let differs = |n: usize| !dot(n) && plane(n) != here;
    if (px + 1 < w && differs(k + 1)) || (py + 1 < h && differs(k + w)) {
        return true;
    }
    let same = |n: usize| !dot(n) && plane(n) == here;
    here.is_some()
        && ((px >= 1 && px + 2 < w && differs(k - 1) && same(k + 1) && differs(k + 2))
            || (py >= 1 && py + 2 < h && differs(k - w) && same(k + w) && differs(k + 2 * w)))
}

/// `a`, and `b` over it: `b` as much as `weight` (0 to 1) says.
fn blend(a: Rgb, b: Rgb, weight: f64) -> Rgb {
    let m = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * weight.clamp(0.0, 1.0)).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Halfway from `a` to `b`.
fn mix(a: Rgb, b: Rgb) -> Rgb {
    let m = |x: u8, y: u8| ((u16::from(x) + u16::from(y)) / 2) as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// The width of the film a lens's focal length is given for, mm: a 35 mm camera's, whose frame is 36 mm across.
pub const FILM: f64 = 36.0;
/// The lens a 3D view is first seen through in perspective, mm.
pub const LENS: f64 = 35.0;
/// The shortest and longest lenses a perspective view takes, mm.
pub const MIN_LENS: f64 = 10.0;
pub const MAX_LENS: f64 = 600.0;
/// How far in front of the eye a perspective picture begins, mm: what is nearer is cut away, on the processor and the card.
pub const NEAR: f64 = 10.0;

/// Where the 3D view looks from, and how much of the model its picture holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Degrees counter-clockwise from east, around the model, of where it looks from.
    pub azimuth: f64,
    /// Degrees above the horizon it looks down from, within ±89.
    pub elevation: f64,
    /// Pixels per mm: at the target, in perspective.
    pub scale: f64,
    /// The model point in the middle of the picture.
    pub target: P3,
    pub width: u32,
    pub height: u32,
    /// In perspective, the focal length of the lens it looks through: mm on a 35 mm camera, whose film ([`FILM`]) is the
    /// picture's width. None for a parallel (axonometric) view. The eye stands back from the target as far as makes `scale`
    /// true there, so orbiting turns it about the target, panning carries both, and zooming walks it in.
    pub lens: Option<f64>,
}

/// A camera's projection, its axes worked out once for the many points of a picture.
#[derive(Clone, Copy)]
pub(crate) struct Projector {
    back: P3,
    right: P3,
    up: P3,
    target: P3,
    middle: (f64, f64),
    scale: f64,
    /// In perspective: the focal length in px, and how far the eye is from the target, mm.
    eye: Option<(f64, f64)>,
}

impl Projector {
    /// The pixel `p` shows at, and how near the camera it is (larger is nearer): mm toward the camera from the target in a
    /// parallel view; in perspective, `d² / a - d` for a point `a` in front of an eye `d` from the target, which is as near as
    /// that is at the target and, as `1 / a` is, runs straight across the picture of a plane. Behind the eye, not a number.
    fn at(&self, p: P3) -> (f64, f64, f64) {
        let d = sub(p, self.target);
        let (x, y, z) = (dot(d, self.right), dot(d, self.up), dot(d, self.back));
        match self.eye {
            None => (self.middle.0 + x * self.scale, self.middle.1 - y * self.scale, z),
            Some((f, e)) => {
                let ahead = e - z;
                if ahead.is_nan() || ahead <= 0.0 {
                    return (f64::NAN, f64::NAN, f64::NEG_INFINITY);
                }
                (self.middle.0 + x * f / ahead, self.middle.1 - y * f / ahead, e * e / ahead - e)
            }
        }
    }

    /// [`Camera::in_front`], through this projector.
    fn line_in_front(&self, a: P3, b: P3) -> Option<[P3; 2]> {
        let (da, db) = (self.ahead(a) - NEAR, self.ahead(b) - NEAR);
        match (da >= 0.0, db >= 0.0) {
            (true, true) => Some([a, b]),
            (false, false) => None,
            _ => {
                let cut = add(a, mul(sub(b, a), da / (da - db)));
                Some(if da >= 0.0 { [a, cut] } else { [cut, b] })
            }
        }
    }

    /// How far in front of the eye `p` is, mm; infinitely, in a parallel view.
    fn ahead(&self, p: P3) -> f64 {
        self.eye.map_or(f64::INFINITY, |(_, e)| e - dot(sub(p, self.target), self.back))
    }

    /// The parts of triangle `p` at least [`NEAR`] in front of the eye, each as the weights of its corners on `p`'s: the
    /// triangle itself where it all is, none where none of it is.
    fn in_front(&self, p: &[P3; 3]) -> ([[P3; 3]; 2], usize) {
        const ONE: [P3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let ahead = p.map(|q| self.ahead(q) - NEAR);
        if ahead.iter().all(|a| *a >= 0.0) {
            return ([ONE, ONE], 1);
        }
        // Sutherland and Hodgman's clipping, to one plane: three corners in, four at most out.
        let mut ring: [P3; 4] = [[0.0; 3]; 4];
        let mut n = 0;
        for k in 0..3 {
            let (j, a, b) = ((k + 1) % 3, ahead[k], ahead[(k + 1) % 3]);
            if a >= 0.0 {
                ring[n.min(3)] = ONE[k];
                n += 1;
            }
            if (a >= 0.0) != (b >= 0.0) && (a - b).abs() > 0.0 {
                let t = a / (a - b);
                ring[n.min(3)] = std::array::from_fn(|i| ONE[k][i] * (1.0 - t) + ONE[j][i] * t);
                n += 1;
            }
        }
        match n {
            3 => ([[ring[0], ring[1], ring[2]], ONE], 1),
            4 => ([[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]], 2),
            _ => ([ONE, ONE], 0),
        }
    }
}

/// The points weights `w` give on triangle `p`'s corners.
pub(crate) fn weighed(p: &[P3; 3], w: &[P3; 3]) -> [P3; 3] {
    w.map(|w| std::array::from_fn(|i| w[0] * p[0][i] + w[1] * p[1][i] + w[2] * p[2][i]))
}

impl Camera {
    /// Toward the camera, and the picture's right and up, in the model.
    pub(crate) fn axes(&self) -> (P3, P3, P3) {
        let (a, e) = (self.azimuth.to_radians(), self.elevation.clamp(-89.0, 89.0).to_radians());
        let back = [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()];
        let right = [-a.sin(), a.cos(), 0.0];
        (back, right, cross(back, right))
    }

    pub(crate) fn projector(&self) -> Projector {
        let (back, right, up) = self.axes();
        let eye = self.focal().zip(self.eye_distance());
        let middle = (f64::from(self.width) / 2.0, f64::from(self.height) / 2.0);
        Projector { back, right, up, target: self.target, middle, scale: self.scale, eye }
    }

    /// In perspective, the lens's focal length in px.
    fn focal(&self) -> Option<f64> {
        let lens = self.lens.filter(|l| l.is_finite() && *l > 0.0)?;
        Some(f64::from(self.width.max(1)) * lens / FILM)
    }

    /// In perspective, how far the eye is from the target, mm.
    pub fn eye_distance(&self) -> Option<f64> {
        Some(self.focal()? / self.scale.max(1e-12))
    }

    /// In perspective, where the eye is.
    pub fn eye(&self) -> Option<P3> {
        let (back, ..) = self.axes();
        Some(add(self.target, mul(back, self.eye_distance()?)))
    }

    /// In perspective, how high the eye is, mm.
    pub fn eye_elevation(&self) -> Option<f64> {
        Some(self.eye()?[2])
    }

    /// The eye raised or lowered to height `z` (in perspective; a parallel view is as it was), looking at the same target from
    /// as far across the plan: it looks down, or up, the more for it.
    pub fn with_eye_elevation(self, z: f64) -> Camera {
        let (Some(eye), Some(f)) = (self.eye(), self.focal()) else { return self };
        if !z.is_finite() {
            return self;
        }
        let across = (eye[0] - self.target[0]).hypot(eye[1] - self.target[1]).max(1e-6);
        let elevation = (z - self.target[2]).atan2(across).to_degrees().clamp(-89.0, 89.0);
        let d = across / elevation.to_radians().cos();
        Camera { elevation, scale: (f / d).clamp(1e-6, 50.0), ..self }
    }

    /// The picture made `width` by `height` px, through `lens` (none for a parallel view). In perspective the eye stays where
    /// it stood, so a wider picture or a longer lens takes in less round the target; a parallel view keeps its scale, and
    /// one turned to perspective keeps it at the target.
    pub fn sized(self, width: u32, height: u32, lens: Option<f64>) -> Camera {
        let next = Camera { width, height, lens, ..self };
        match (self.eye_distance(), next.focal()) {
            (Some(d), Some(f)) => Camera { scale: (f / d).clamp(1e-6, 50.0), ..next },
            _ => next,
        }
    }

    /// The camera that stands at `eye`, looking at `target`, through `lens`, into a picture `width` by `height` px: the
    /// exact view of [`ViewCamera`](crate::model::ViewCamera) (its eye and target), so `eye()` is `eye` and `target` is
    /// `target` — the render path for a camera view. Its azimuth and elevation are the direction from the eye to the
    /// target, as [`axes`](Self::axes) reads them.
    pub fn at(eye: P3, target: P3, lens: f64, width: u32, height: u32) -> Camera {
        let lens = lens.clamp(MIN_LENS, MAX_LENS);
        let back = sub(eye, target);
        let d = dot(back, back).sqrt().max(1e-9);
        let back = mul(back, 1.0 / d);
        // The angle of `back`, as axes() rebuilds it: up within ±89°, and round from east.
        let elevation = back[2].clamp(-1.0, 1.0).asin().to_degrees().clamp(-89.0, 89.0);
        let azimuth = back[1].atan2(back[0]).to_degrees();
        let f = f64::from(width.max(1)) * lens / FILM;
        let scale = (f / d).clamp(1e-6, 50.0);
        Camera { azimuth, elevation, scale, target, width, height, lens: Some(lens) }
    }

    /// The pixel `p` shows at, and how near the camera it is (larger is nearer): mm toward the camera from the target in a
    /// parallel view, and as near as that at the target in perspective (where it is `d² / a - d` for a point `a` in front of
    /// an eye `d` from the target, which runs straight across the picture of a plane). Behind the eye, not a number.
    pub fn project(&self, p: P3) -> (f64, f64, f64) {
        self.projector().at(p)
    }

    /// The model point that pixel `(x, y)` shows at nearness `z`, as [`project`](Self::project) gives it.
    pub fn point_at(&self, (x, y): (f64, f64), z: f64) -> P3 {
        let (back, ..) = self.axes();
        let p = self.unproject((x, y));
        match (self.eye(), self.eye_distance()) {
            (Some(eye), Some(d)) => add(eye, mul(sub(p, eye), d / (z + d))),
            _ => add(p, mul(back, z)),
        }
    }

    /// Toward the camera from `p`: from anywhere the same way in a parallel view, toward the eye in perspective.
    pub fn toward(&self, p: P3) -> P3 {
        match self.eye() {
            Some(eye) => sub(eye, p),
            None => self.axes().0,
        }
    }

    /// What of the line from `a` to `b` is at least [`NEAR`] in front of the eye: all of it in a parallel view.
    pub fn in_front(&self, a: P3, b: P3) -> Option<[P3; 2]> {
        self.projector().line_in_front(a, b)
    }

    /// How much nearer, in nearness as [`project`](Self::project) gives it, a surface may be than a line at nearness `z` and
    /// leave it showing: `px` pixels' worth, which in perspective is less the further off it is.
    pub fn slack(&self, px: f64, z: f64) -> f64 {
        let base = px / self.scale.max(1e-9);
        match self.eye_distance() {
            Some(d) => base * (1.0 + z / d).max(0.0),
            None => base,
        }
    }

    /// The point at pixel `(x, y)` on the horizontal plane at height `z`; none where the view is
    /// level with it, or in perspective where the plane is behind the eye there.
    pub fn on_plane(&self, at: (f64, f64), z: f64) -> Option<P3> {
        let (back, ..) = self.axes();
        let p = self.unproject(at);
        let (from, along) = match self.eye() {
            Some(eye) => (eye, unit(sub(p, eye))),
            None => (p, back),
        };
        let t = (z - from[2]) / along[2];
        (along[2].abs() > 1e-9 && t.is_finite() && (self.lens.is_none() || t > 0.0)).then(|| add(from, mul(along, t)))
    }

    /// The point at pixel `(x, y)` on `plane`, level or sloped; none where the view runs along it, or in perspective where it
    /// is behind the eye there.
    pub fn on_slope(&self, at: (f64, f64), plane: Plane) -> Option<P3> {
        let (back, ..) = self.axes();
        let p = self.unproject(at);
        let (from, along) = match self.eye() {
            Some(eye) => (eye, unit(sub(p, eye))),
            None => (p, back),
        };
        // Along the ray, the height left over the plane falls by `rate` a mm.
        let rate = along[2] - plane.g.0 * along[0] - plane.g.1 * along[1];
        let t = (plane.at(P2(from[0], from[1])) - from[2]) / rate;
        (rate.abs() > 1e-9 && t.is_finite() && (self.lens.is_none() || t > 0.0)).then(|| add(from, mul(along, t)))
    }

    /// The model point at pixel `at`, `z` toward the camera from the plane through the target (as `project` says it).
    pub fn at_depth(&self, at: (f64, f64), z: f64) -> P3 {
        let (back, ..) = self.axes();
        add(self.unproject(at), mul(back, z))
    }

    /// The point at pixel `(x, y)` on the plane through `origin` square to `normal`; none where the view is edge-on to it, or
    /// in perspective where the plane is behind the eye there.
    pub fn on(&self, at: (f64, f64), origin: P3, normal: P3) -> Option<P3> {
        let (back, ..) = self.axes();
        let p = self.unproject(at);
        let (from, along) = match self.eye() {
            Some(eye) => (eye, unit(sub(p, eye))),
            None => (p, back),
        };
        let facing = dot(along, normal);
        let t = dot(sub(origin, from), normal) / facing;
        (facing.abs() > 1e-9 && t.is_finite() && (self.lens.is_none() || t > 0.0)).then(|| add(from, mul(along, t)))
    }

    /// The model point at pixel `(x, y)` on the plane through the target, square to the view.
    pub fn unproject(&self, (x, y): (f64, f64)) -> P3 {
        let (_, right, up) = self.axes();
        let (dx, dy) = ((x - f64::from(self.width) / 2.0) / self.scale, (y - f64::from(self.height) / 2.0) / self.scale);
        add(self.target, sub(mul(right, dx), mul(up, dy)))
    }

    /// Turned `around` degrees about the target and raised `up` degrees. The azimuth stays within
    /// (-180, 180].
    pub fn orbit(self, around: f64, up: f64) -> Camera {
        let a = (self.azimuth + around).rem_euclid(360.0);
        Camera { azimuth: if a > 180.0 { a - 360.0 } else { a }, elevation: (self.elevation + up).clamp(-89.0, 89.0), ..self }
    }

    /// Moved so the model point under pixel `from` comes under pixel `to`: in perspective, the point on the plane through
    /// the target.
    pub fn pan(self, from: (f64, f64), to: (f64, f64)) -> Camera {
        Camera { target: add(self.target, sub(self.unproject(from), self.unproject(to))), ..self }
    }

    /// Zoomed by `factor` about pixel `at`, which keeps its model point (in perspective, on the plane through the target,
    /// which the eye walks toward).
    pub fn zoom(self, factor: f64, at: (f64, f64)) -> Camera {
        let p = self.unproject(at);
        let zoomed = Camera { scale: (self.scale * factor).clamp(1e-6, 50.0), ..self };
        zoomed.pan(zoomed.project_xy(p), at)
    }

    /// Turned as [`orbit`](Self::orbit) turns it, but about `pivot` rather than the target: the whole camera turns round
    /// `pivot` as its axes turn, so `pivot` stays on the pixel it showed at, in perspective too.
    pub fn orbit_about(self, around: f64, up: f64, pivot: P3) -> Camera {
        let turned = self.orbit(around, up);
        let ((b0, r0, u0), (b1, r1, u1)) = (self.axes(), turned.axes());
        let v = sub(self.target, pivot);
        let target = add(pivot, add(add(mul(b1, dot(v, b0)), mul(r1, dot(v, r0))), mul(u1, dot(v, u0))));
        if target.iter().all(|x| x.is_finite()) { Camera { target, ..turned } } else { turned }
    }

    /// Zoomed by `factor` toward `pivot`, which stays on the pixel it showed at: everything closes in on it, the target and
    /// (in perspective) the eye, as [`zoom`](Self::zoom) closes in on the point on the plane through the target.
    pub fn zoom_about(self, factor: f64, pivot: P3) -> Camera {
        let scale = (self.scale * factor).clamp(1e-6, 50.0);
        let k = scale / self.scale;
        let target = add(pivot, mul(sub(self.target, pivot), 1.0 / k));
        if k.is_finite() && k > 0.0 && target.iter().all(|x| x.is_finite()) { Camera { scale, target, ..self } } else { self }
    }

    /// Flown, as the 3D view's fly mode moves it: turned `around` degrees and up `up` degrees about the eye (the target about
    /// the target in a parallel view), as [`orbit`](Self::orbit) turns its axes, so the eye stands still and looks elsewhere;
    /// then carried `step` mm: forward where it now looks, to the picture's right, and straight up. The eye and the target go
    /// together, so it sees as far as before.
    pub fn flown(self, step: P3, around: f64, up: f64) -> Camera {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (around, up) = (finite(around), finite(up));
        let turned = self.orbit_about(around, up, self.eye().unwrap_or(self.target));
        let (back, right, _) = turned.axes();
        let [ahead, aside, rise] = step.map(finite);
        let moved = add(add(mul(back, -ahead), mul(right, aside)), [0.0, 0.0, rise]);
        let target = add(turned.target, moved);
        if target.iter().all(|x| x.is_finite() && x.abs() < 1e12) { Camera { target, ..turned } } else { turned }
    }

    /// How far, mm, a drag on the picture from pixel `from` to pixel `to` moves model point `at` along the model's axis `axis`
    /// (0 for x, 1 for y, 2 for z): the drag's part along that axis as the picture shows it there. None where the axis points
    /// at the camera.
    pub fn along(&self, axis: usize, at: P3, from: (f64, f64), to: (f64, f64)) -> Option<f64> {
        let unit: P3 = std::array::from_fn(|i| if i == axis { 1.0 } else { 0.0 });
        // In perspective, a mm along the axis shows shorter the further off it is: the point on the axis through `at` nearest
        // the line from the eye through each pixel, so what is dragged stays under the pointer.
        if let Some(eye) = self.eye() {
            let on_axis = |q: (f64, f64)| {
                let ray = sub(self.unproject(q), eye);
                let (b, c, w) = (dot(unit, ray), dot(ray, ray), sub(at, eye));
                let square = c - b * b;
                (axis < 3 && square > 1e-9 * c).then(|| (b * dot(ray, w) - c * dot(unit, w)) / square)
            };
            return Some(on_axis(to)? - on_axis(from)?).filter(|d| d.is_finite());
        }
        let (o, e) = (self.project_xy(at), self.project_xy(add(at, unit)));
        let (dx, dy) = (e.0 - o.0, e.1 - o.1);
        let shown = dx * dx + dy * dy;
        // Less than a twentieth of a pixel for 100 m: square to the picture.
        (axis < 3 && shown > (0.05 / 1e5f64).powi(2)).then(|| ((to.0 - from.0) * dx + (to.1 - from.1) * dy) / shown)
    }

    fn project_xy(&self, p: P3) -> (f64, f64) {
        let (x, y, _) = self.project(p);
        (x, y)
    }
}

/// `cam` with its eye in the middle of `m`'s plan, 1.6 m up, a metre from its target and looking level through a 20 mm lens:
/// for tests of what a camera inside a building sees.
#[doc(hidden)]
pub fn inside(m: &Model, cam: Camera) -> Camera {
    let (lo, hi) = m.model_box().unwrap_or(([0.0; 3], [0.0; 3]));
    let cam = Camera { elevation: 0.0, lens: Some(20.0), ..cam };
    let (back, ..) = cam.axes();
    let middle = [(lo[0] + hi[0]) / 2.0 - back[0] * 1000.0, (lo[1] + hi[1]) / 2.0 - back[1] * 1000.0, 1600.0];
    let f = cam.focal().unwrap_or(1.0);
    Camera { target: middle, scale: f / 1000.0, ..cam }
}

/// A rectangle of a plane drawn into a 3D picture as a work plane is shown, and its patch (`Image::draw_marks`, and the card's
/// `fs_marks`): from `lo` to `hi` along its `axes` (across it and up it, unit and square to each other) from `origin`,
/// filled with `fill`, grid lines `step` apart through `origin` (none for 0) in `grid`, and its outline `edge_width` pixels
/// wide inside it in `edge`. Each colour is premultiplied red, green, blue and alpha, laid over what is there. It is depth
/// tested as a surface is: hidden where an opaque surface stands nearer the camera, by more than half a pixel's worth (so
/// a face it lies on, a level's floor top, doesn't hide it), and seen through its fill elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneMark {
    pub origin: P3,
    pub axes: (P3, P3),
    pub lo: (f64, f64),
    pub hi: (f64, f64),
    pub step: f64,
    pub fill: [u8; 4],
    pub grid: [u8; 4],
    pub edge: [u8; 4],
    pub edge_width: f64,
}

/// How much nearer than a mark, in pixels' worth of depth, a surface must be to hide it: the card's `MARK_SLACK`.
pub const MARK_SLACK: f64 = 0.5;

/// `c` laid over `under`, both premultiplied and 0 to 255, unclamped: the card blends a pixel's marks so, then lays them over
/// the picture once.
fn laid(c: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    let keep = 1.0 - c[3] / 255.0;
    std::array::from_fn(|i| c[i] + under[i] * keep)
}

/// Mark `m` laid over what `acc` holds of the marks before it at each pixel (`width` by `height`), hidden where `depth`
/// (nearness, as [`Camera::project`] gives it; none for a picture with no surfaces) says an opaque surface is nearer.
fn paint_mark(acc: &mut [[f32; 4]], depth: &[f32], (w, h): (usize, usize), cam: &Camera, m: &PlaneMark) {
    let (across, up) = m.axes;
    let normal = unit(cross(across, up));
    if acc.len() < w * h {
        return;
    }
    // Where each pixel's ray meets the plane, in its axes, and how near the camera that is.
    let at: Vec<Option<(f64, f64, f64)>> = (0..w * h)
        .map(|k| {
            let p = cam.on(((k % w) as f64 + 0.5, (k / w) as f64 + 0.5), m.origin, normal)?;
            let d = sub(p, m.origin);
            Some((dot(d, across), dot(d, up), cam.project(p).2))
        })
        .collect();
    let float = |c: [u8; 4]| c.map(f32::from);
    let near = |v: f64, mark: f64, reach: f64| (v - mark).abs() <= reach;
    let (lo, hi) = (m.lo, m.hi);
    for k in 0..w * h {
        let Some((u, v, z)) = at[k] else { continue };
        if u < lo.0 || u > hi.0 || v < lo.1 || v > hi.1 {
            continue;
        }
        if depth.get(k).is_some_and(|s| s.is_finite() && f64::from(*s) > z + cam.slack(MARK_SLACK, z)) {
            continue;
        }
        // How far the plane runs across a pixel here: half that either side of a line is that line's pixel.
        let next = |j: usize| at.get(j).copied().flatten();
        let (mut fu, mut fv) = (0.0f64, 0.0f64);
        for (ok, j) in [(k % w + 1 < w, k + 1), (k / w + 1 < h, k + w)] {
            if let Some((u2, v2, _)) = next(j).filter(|_| ok) {
                (fu, fv) = (fu.max((u2 - u).abs()), fv.max((v2 - v).abs()));
            }
        }
        let r = fu.max(fv) / 2.0;
        let e = 2.0 * r * m.edge_width;
        let mut c = float(m.fill);
        if near(u, lo.0, e) || near(u, hi.0, e) || near(v, lo.1, e) || near(v, hi.1, e) {
            c = laid(float(m.edge), c);
        } else if m.step > 0.0 && (near(u, (u / m.step).round() * m.step, r) || near(v, (v / m.step).round() * m.step, r)) {
            c = laid(float(m.grid), c);
        }
        acc[k] = laid(c, acc[k]);
    }
}

/// Each element's face on each of its planes (numbered one more, as a card's ids give them), as the processor names the face of
/// each triangle: what [`Image::from_card`] reads a pixel's face from, made once for a scene.
pub struct CardFaces(HashMap<(Id, u32), &'static str>);

impl CardFaces {
    pub fn of(scene: &Scene) -> CardFaces {
        let mut face_of: HashMap<(Id, u32), &'static str> = HashMap::new();
        for (i, t) in scene.tris.iter().enumerate() {
            if let Some(plane) = scene.planes.get(i) {
                face_of.entry((t.owner, plane.saturating_add(1))).or_insert_with(|| scene.faces.get(i).unwrap_or(""));
            }
        }
        CardFaces(face_of)
    }
}

/// A picture of the 3D view: its pixels, and which element each one shows.
#[derive(Clone)]
pub struct Image {
    /// The picture's own pixels, which a half picture makes half the view's.
    pub width: u32,
    pub height: u32,
    /// The view's logical size in pixels, which picking and points use: the same as `width` and `height` unless the picture
    /// was made at a scale (a half picture while the camera moves).
    pub view_width: u32,
    pub view_height: u32,
    /// Row by row: red, green, blue and alpha.
    pub rgba: Vec<u8>,
    /// Each pixel's triangle (`u32::MAX` for none), how near the camera the opaque surface there is (none in a wireframe),
    /// and each triangle's element.
    hit: Arc<Vec<u32>>,
    depth: Arc<Vec<f32>>,
    owners: Arc<Vec<Id>>,
    faces: Arc<Faces>,
    section_paint: Option<Arc<SectionPaint>>,
}

struct SectionPaint {
    base: Vec<u8>,
    edges: Vec<bool>,
}

impl Image {
    fn empty() -> Self {
        Self {
            width: 1,
            height: 1,
            view_width: 1,
            view_height: 1,
            rgba: vec![255; 4],
            hit: Arc::new(vec![u32::MAX]),
            depth: Arc::new(Vec::new()),
            owners: Arc::new(Vec::new()),
            faces: Arc::default(),
            section_paint: None,
        }
    }

    /// A section's or an elevation's picture as a card drew it from `mesh` of `scene` ([`crate::render::SectionCard`]): its
    /// pixels `rgba`, `width` by `height`, and at each pixel the plane and the element the card's ids give (each one more than
    /// its number in the scene's planes and the mesh's owners; 0 for none). It picks, selects, tints and is covered as the
    /// processor's picture is: each pixel's element and the face of it there, by its plane, and its ink as the edges a tint
    /// takes whole. It has no depths.
    pub fn from_card(width: u32, height: u32, rgba: Vec<u8>, ids: &[[u32; 2]], mesh: &gpu::Mesh, faces: &CardFaces) -> Image {
        let n = (width as usize).saturating_mul(height as usize);
        let face_of = &faces.0;
        // One slot for each element and plane a pixel shows, which the picture's `hit` points at.
        let mut slots: HashMap<[u32; 2], u32> = HashMap::new();
        let (mut owners, mut faces): (Vec<Id>, Vec<&'static str>) = (Vec::new(), Vec::new());
        let mut hit = vec![u32::MAX; n];
        for (k, [plane, owner]) in ids.iter().take(n).enumerate() {
            let Some(id) = owner.checked_sub(1).and_then(|o| mesh.owners.get(o as usize)).map(|o| o.id) else { continue };
            let slot = *slots.entry([*plane, *owner]).or_insert_with(|| {
                owners.push(id);
                faces.push(face_of.get(&(id, *plane)).copied().unwrap_or(""));
                u32::try_from(owners.len() - 1).unwrap_or(u32::MAX)
            });
            if let Some(h) = hit.get_mut(k) {
                *h = slot;
            }
        }
        let mut rgba = rgba;
        rgba.resize(n * 4, 255);
        // A hidden-line picture's ink is its edges.
        let edges = rgba.as_chunks::<4>().0.iter().map(|px| Rgb(px[0], px[1], px[2]) != crate::render::PAPER).collect();
        Image {
            width,
            height,
            section_paint: Some(Arc::new(SectionPaint { base: rgba.clone(), edges })),
            rgba,
            hit: Arc::new(hit),
            depth: Arc::new(Vec::new()),
            owners: Arc::new(owners),
            faces: Arc::new(faces.into_iter().collect()),
            view_width: width,
            view_height: height,
        }
    }

    /// Whether the picture is the view's own size, not a scaled stand-in while the camera moves.
    pub fn is_full(&self) -> bool {
        self.width == self.view_width && self.height == self.view_height
    }

    /// Repaint a section's hover/selection without rebuilding geometry or visibility.
    /// Returns false for other images, whose shaded transparency needs a different compositor.
    /// Picking, face information and coverage remain those of the original image.
    pub fn retint_section(&mut self, tints: &[(Id, Rgb)]) -> bool {
        let Some(paint) = &self.section_paint else { return false };
        self.rgba.clone_from(&paint.base);
        let tints: BTreeMap<Id, Rgb> = tints.iter().copied().collect();
        for (k, px) in self.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let tint = self.hit.get(k).and_then(|t| self.owners.get(*t as usize)).and_then(|o| tints.get(o));
            if let Some(tint) = tint {
                let c = if paint.edges.get(k).copied().unwrap_or(false) { *tint } else { mix(Rgb(px[0], px[1], px[2]), *tint) };
                px[..3].copy_from_slice(&[c.0, c.1, c.2]);
            }
        }
        true
    }

    /// Whether pixel `i` (row by row) shows nothing: no surface there, nothing seen through, no line or point drawn over the
    /// paper. Where a background shows.
    pub fn empty_at(&self, i: usize) -> bool {
        self.hit.get(i).is_none_or(|t| *t == u32::MAX) && self.rgba.get(i * 4..i * 4 + 3) == Some(&[PAPER.0, PAPER.1, PAPER.2][..])
    }

    /// The picture's pixel at view point `(x, y)`: the view's coordinates, which a scaled picture maps to its own.
    fn index(&self, x: f64, y: f64) -> Option<usize> {
        let (vw, vh) = (f64::from(self.view_width.max(1)), f64::from(self.view_height.max(1)));
        if !(x >= 0.0 && y >= 0.0 && x < vw && y < vh) {
            return None;
        }
        let px = (x * f64::from(self.width) / vw) as usize;
        let py = (y * f64::from(self.height) / vh) as usize;
        (px < self.width as usize && py < self.height as usize).then(|| py * self.width as usize + px)
    }

    /// The view point at the middle of the picture's pixel `k`.
    fn view_at(&self, k: usize) -> (f64, f64) {
        let w = self.width.max(1) as usize;
        (
            ((k % w) as f64 + 0.5) * f64::from(self.view_width) / f64::from(self.width.max(1)),
            ((k / w) as f64 + 0.5) * f64::from(self.view_height) / f64::from(self.height.max(1)),
        )
    }

    /// Whether it is `other` to the pixel: its colours, and what each pixel picks, its face, and whether it's covered.
    #[cfg(test)]
    pub(crate) fn same_as(&self, other: &Image) -> Result<(), String> {
        if (self.width, self.height) != (other.width, other.height) {
            return Err(format!("{}x{} against {}x{}", self.width, self.height, other.width, other.height));
        }
        for y in 0..self.height {
            for x in 0..self.width {
                let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let k = 4 * (y as usize * self.width as usize + x as usize);
                let (a, b) = (self.rgba.get(k..k + 4), other.rgba.get(k..k + 4));
                let mine = (a, self.pick(fx, fy), self.face(fx, fy), self.covered(fx, fy));
                let theirs = (b, other.pick(fx, fy), other.face(fx, fy), other.covered(fx, fy));
                if mine != theirs {
                    return Err(format!("pixel ({x}, {y}): {mine:?} against {theirs:?}"));
                }
            }
        }
        Ok(())
    }

    /// A plane drawn into the picture taken through `cam`, as a work plane is shown: the patch of it from `lo` to `hi` (along
    /// `across` and `up` from `origin`, unit and square to each other) tinted, with grid lines `step` apart through `origin`
    /// and its outline, a pixel wide wherever it is seen. Each colour is premultiplied red, green, blue and alpha, laid over
    /// what is there. Only where no opaque surface stands nearer the camera than the plane: a form in front of it hides it,
    /// one behind it is seen through its tint ([`PlaneMark`]).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_plane(
        &mut self,
        cam: &Camera,
        origin: P3,
        axes: (P3, P3),
        (lo, hi): ((f64, f64), (f64, f64)),
        step: f64,
        fill: [u8; 4],
        grid: [u8; 4],
        edge: [u8; 4],
    ) {
        self.draw_marks(cam, &[PlaneMark { origin, axes, lo, hi, step, fill, grid, edge, edge_width: 1.0 }]);
    }

    /// `marks` drawn into the picture taken through `cam`, one over another, each where no opaque surface stands nearer.
    pub fn draw_marks(&mut self, cam: &Camera, marks: &[PlaneMark]) {
        let mut rgba = std::mem::take(&mut self.rgba);
        self.mark(&mut rgba, cam, marks);
        self.rgba = rgba;
    }

    /// `marks` drawn over `rgba` (red, green, blue and alpha, as big as this picture: this picture's pixels as they are
    /// shown), as [`draw_marks`](Self::draw_marks) draws them into it, hidden where this picture's opaque surfaces are nearer.
    pub fn mark(&self, rgba: &mut [u8], cam: &Camera, marks: &[PlaneMark]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut acc = vec![[0.0f32; 4]; w * h];
        for m in marks {
            paint_mark(&mut acc, &self.depth, (w, h), cam, m);
        }
        // All of a pixel's marks laid over it at once, as the card blends them.
        for (px, c) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&acc).filter(|(_, c)| c[3] > 0.0 || c[..3].iter().any(|v| *v > 0.0)) {
            let under = [f32::from(px[0]), f32::from(px[1]), f32::from(px[2]), 255.0];
            let out = laid(*c, under);
            for i in 0..3 {
                px[i] = out[i].round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    /// The line from `a` to `b` drawn into the picture taken through `cam`, `width` pixels wide in `color` (premultiplied red,
    /// green, blue and alpha, laid over what is there), where no opaque surface stands nearer than it by more than
    /// [`MARK_SLACK`] pixels' worth: a line a form stands in front of is hidden there, as a mark is.
    pub fn draw_line(&mut self, cam: &Camera, [a, b]: [P3; 2], width: f64, color: [u8; 4]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let Some([a, b]) = cam.in_front(a, b) else { return };
        let (pa, pb) = (cam.project(a), cam.project(b));
        if ![pa.0, pa.1, pb.0, pb.1].iter().all(|v| v.is_finite()) {
            return;
        }
        // A step at most half a pixel along it on screen, each step's point found along the line in the model.
        let long = ((pb.0 - pa.0).hypot(pb.1 - pa.1) * 2.0).ceil().min(1e5) as usize + 1;
        let reach = (width / 2.0).max(0.5);
        let mut done = vec![false; w * h];
        for i in 0..=long {
            let t = i as f64 / long as f64;
            let (x, y, z) = cam.project(add(a, mul(sub(b, a), t)));
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                continue;
            }
            let (x0, x1) = ((x - reach).floor().max(0.0) as usize, ((x + reach).ceil().max(0.0) as usize).min(w));
            let (y0, y1) = ((y - reach).floor().max(0.0) as usize, ((y + reach).ceil().max(0.0) as usize).min(h));
            for py in y0..y1 {
                for px in x0..x1 {
                    let k = py * w + px;
                    let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
                    if done[k] || (cx - x).abs() > reach || (cy - y).abs() > reach {
                        continue;
                    }
                    if self.depth.get(k).is_some_and(|s| s.is_finite() && f64::from(*s) > z + cam.slack(MARK_SLACK, z)) {
                        continue;
                    }
                    done[k] = true;
                    let keep = 1.0 - f32::from(color[3]) / 255.0;
                    for (v, c) in self.rgba[4 * k..4 * k + 3].iter_mut().zip(color) {
                        *v = (f32::from(c) + f32::from(*v) * keep).round().min(255.0) as u8;
                    }
                }
            }
        }
    }

    /// Whether a pixel is covered by model geometry, including linked elements and meshes
    /// without named faces. Canvas backgrounds may show through only where this is false.
    pub fn covered(&self, x: f64, y: f64) -> bool {
        self.index(x, y).and_then(|i| self.hit.get(i)).is_some_and(|t| *t != u32::MAX)
    }

    /// The point of the model's surface the pixel at `(x, y)` shows, through `cam`, the camera it was taken through: the
    /// nearest opaque surface there. None where nothing is, and in a wireframe, which has no surfaces.
    pub fn point(&self, cam: &Camera, x: f64, y: f64) -> Option<P3> {
        let k = self.index(x, y)?;
        let z = *self.depth.get(k)?;
        (z.is_finite()).then(|| cam.at_depth(self.view_at(k), f64::from(z)))
    }

    /// The element the pixel at `(x, y)` shows.
    pub fn pick(&self, x: f64, y: f64) -> Option<Id> {
        let t = *self.hit.get(self.index(x, y)?)?;
        self.owners.get(t as usize).copied().filter(|id| !crate::link::is_linked(*id))
    }

    /// The face of the element the pixel at `(x, y)` shows, as paint names it: `exterior` or `interior` for a wall's, `top` or
    /// `bottom` for a floor's, a roof's or a ceiling's, `all` for another's; none where it's on no face that can be painted.
    pub fn face(&self, x: f64, y: f64) -> Option<&'static str> {
        let t = *self.hit.get(self.index(x, y)?)?;
        self.faces.get(t as usize).filter(|f| !f.is_empty())
    }

    /// The elements the picture shows in the box from pixel `a` to `b`: those it shows only
    /// inside it, or with `crossing`, any of.
    pub fn in_box(&self, a: (f64, f64), b: (f64, f64), crossing: bool) -> Vec<Id> {
        let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        // Each element: whether all of it is inside, and whether any of it is.
        let mut seen: BTreeMap<Id, (bool, bool)> = BTreeMap::new();
        for (k, t) in self.hit.iter().enumerate() {
            let Some(&id) = self.owners.get(*t as usize).filter(|id| !crate::link::is_linked(**id)) else { continue };
            let (x, y) = self.view_at(k);
            let inside = (lo.0..=hi.0).contains(&x) && (lo.1..=hi.1).contains(&y);
            let e = seen.entry(id).or_insert((true, false));
            *e = (e.0 && inside, e.1 || inside);
        }
        seen.into_iter().filter(|(_, (all, any))| if crossing { *any } else { *all }).map(|(id, _)| id).collect()
    }

    /// Every element the picture shows.
    pub fn shows(&self) -> BTreeSet<Id> {
        self.hit.iter().filter_map(|t| self.owners.get(*t as usize).copied()).filter(|id| !crate::link::is_linked(*id)).collect()
    }

    /// The colour of the pixel at `(x, y)`; the paper's, off the picture.
    pub fn color(&self, x: f64, y: f64) -> Rgb {
        match self.index(x, y).and_then(|k| self.rgba.get(4 * k..4 * k + 3)) {
            Some([r, g, b]) => Rgb(*r, *g, *b),
            _ => PAPER,
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let size = tiny_skia::IntSize::from_wh(self.width, self.height).ok_or("the picture's size is out of range")?;
        let pm = tiny_skia::Pixmap::from_vec(self.rgba.clone(), size).ok_or("the picture's size is out of range")?;
        pm.encode_png().map_err(|e| e.to_string())
    }
}

/// A shaped floor's handles in the 3D view: its points and corners, in plan and in the model; and its edges, as plan pairs.
pub type ShapeHandles = (Vec<(P2, P3)>, Vec<(P2, P2)>);

/// A floor's shape as the 3D view edits it: each of its shape's points and its outline's and openings' corners, in plan and
/// where its top is there; and the edges between them (split lines, the outline's and the openings'), as pairs of those.
pub fn shape_handles(m: &Model, f: &crate::model::Floor) -> ShapeHandles {
    let faces = m.floor_faces(f);
    let top = |q: P2| {
        let near = |r: &[P2]| geom::contains(r, q) || geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= crate::model::TOL);
        faces.iter().find(|(r, _)| near(r)).map_or_else(|| m.floor_top(f).at(q), |(_, plane)| plane.at(q))
    };
    let rings = || std::iter::once(&f.boundary).chain(&f.openings);
    let mut handles: Vec<(P2, P3)> = Vec::new();
    for q in f.shape.points.iter().map(|p| p.at).chain(rings().flatten().copied()) {
        if !handles.iter().any(|(h, _)| h.dist(q) <= crate::model::TOL) {
            handles.push((q, [q.0, q.1, top(q)]));
        }
    }
    let edges = f.shape.lines.iter().map(|l| (l.a, l.b)).chain(rings().flat_map(|r| geom::ring_edges(r))).collect();
    (handles, edges)
}

/// Where a shape snap lands in plan, the edge it's on (in plan, or in the model) to light up, and which it was.
pub type PlanSnap = (P2, Option<(P2, P2)>, ShapeSnap);
pub type ModelSnap = (P2, Option<[P3; 2]>, ShapeSnap);

/// What a shape snap found, by priority: a point or corner, an edge's middle, or the nearest point along an edge. (Its
/// edges meet only at its points, being one triangulation's, so an intersection is always an endpoint.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeSnap {
    Endpoint,
    Midpoint,
    Nearest,
}

/// Where Add Point or Add Split Line snaps near plan point `q` on floor `f`'s top in a plan, within `reach` mm: the nearest
/// point or corner; else the middle of an edge (its outline's, an opening's, a split line, or a crease between its planes);
/// else the nearest point on the nearest edge; with the edge to light up, and which it was. None away from them all.
pub fn shape_snap_plan(m: &Model, f: &crate::model::Floor, q: P2, reach: f64) -> Option<PlanSnap> {
    let (handles, mut edges) = shape_handles(m, f);
    if let Some((c, _)) = handles.iter().map(|(c, _)| (*c, c.dist(q))).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1)) {
        return Some((c, None, ShapeSnap::Endpoint));
    }
    edges.extend(m.shape_creases(f).into_iter().map(|[a, b]| (P2(a[0], a[1]), P2(b[0], b[1]))));
    let mid = |(a, b): (P2, P2)| (a + b) * 0.5;
    if let Some(&e) = edges.iter().filter(|e| mid(**e).dist(q) <= reach).min_by(|x, y| mid(**x).dist(q).total_cmp(&mid(**y).dist(q))) {
        return Some((mid(e), Some(e), ShapeSnap::Midpoint));
    }
    let (a, b) = edges
        .into_iter()
        .map(|(a, b)| (a, b, geom::dist_to_segment(q, a, b)))
        .filter(|(.., d)| *d <= reach)
        .min_by(|x, y| x.2.total_cmp(&y.2))
        .map(|(a, b, _)| (a, b))?;
    let t = geom::param_on_segment(q, a, b).clamp(0.0, 1.0);
    Some((a + (b - a) * t, Some((a, b)), ShapeSnap::Nearest))
}

/// Where Add Point or Add Split Line snaps near pixel `at` on floor `f`'s top in the 3D view through `cam`, within `reach`
/// pixels, as in a plan (`shape_snap_plan`): the nearest point or corner; else an edge's middle; else the point under the
/// cursor on the nearest edge; with that edge in the model to light up, and which it was. None away from them all.
pub fn shape_snap_3d(m: &Model, f: &crate::model::Floor, cam: &Camera, at: (f64, f64), reach: f64) -> Option<ModelSnap> {
    let (handles, edges) = shape_handles(m, f);
    let q = P2(at.0, at.1);
    let shown = |p: P3| {
        let (x, y, z) = cam.project(p);
        (x.is_finite() && y.is_finite() && z.is_finite()).then_some(P2(x, y))
    };
    let corner =
        handles.iter().filter_map(|(c, p)| Some((*c, shown(*p)?.dist(q)))).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((c, _)) = corner {
        return Some((c, None, ShapeSnap::Endpoint));
    }
    // The edges in the model: the creases between its planes (its outline's and openings' edges among them), and its split
    // lines, where its top is.
    let height = |p: P2| m.floor_top(f).at(p) + m.shape_height(f, p);
    let lift = |p: P2| [p.0, p.1, height(p)];
    let mut lines: Vec<[P3; 2]> = m.shape_creases(f);
    lines.extend(edges.iter().map(|&(a, b)| [lift(a), lift(b)]));
    let lerp = |[a, b]: [P3; 2], t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
    let mid_off = |e: [P3; 2]| shown(lerp(e, 0.5)).map_or(f64::INFINITY, |s| s.dist(q));
    if let Some(&e) = lines.iter().filter(|e| mid_off(**e) <= reach).min_by(|x, y| mid_off(**x).total_cmp(&mid_off(**y))) {
        let p = lerp(e, 0.5);
        return Some((P2(p[0], p[1]), Some(e), ShapeSnap::Midpoint));
    }
    let off = |e: [P3; 2], t: f64| shown(lerp(e, t)).map_or(f64::INFINITY, |s| s.dist(q));
    // Along an edge, how far its picture lies from the cursor falls then rises, even in perspective: narrowed down to it.
    let nearest = |e: [P3; 2]| {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..60 {
            let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if off(e, a) < off(e, b) { hi = b } else { lo = a }
        }
        let t = (lo + hi) / 2.0;
        (t, off(e, t))
    };
    let (e, t, _) = lines
        .into_iter()
        .map(|e| {
            let (t, d) = nearest(e);
            (e, t, d)
        })
        .filter(|(.., d)| *d <= reach)
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    let p = lerp(e, t);
    Some((P2(p[0], p[1]), Some(e), ShapeSnap::Nearest))
}

/// Where pixel `at` meets floor `f`'s top in the 3D view through `cam`, in plan: on the nearest of its planes there.
pub fn on_floor_top(m: &Model, f: &crate::model::Floor, cam: &Camera, at: (f64, f64)) -> Option<P2> {
    let mut best: Option<(f64, P2)> = None;
    for (ring, plane) in m.floor_faces(f) {
        let Some(p) = cam.on_slope(at, plane) else { continue };
        let q = P2(p[0], p[1]);
        let inside = geom::contains(&ring, q) || geom::ring_edges(&ring).any(|(a, b)| geom::dist_to_segment(q, a, b) <= crate::model::TOL);
        let near = cam.project(p).2;
        if inside && near.is_finite() && best.is_none_or(|(n, _)| near > n) {
            best = Some((near, q));
        }
    }
    best.map(|(_, q)| q)
}

/// What of floor `f`'s shape a click at plan point `q` picks in a plan, within `reach` mm, as `Floor::shape_pick` does, its
/// folding lines among its edges (`Model::shape_folds`): the nearest point or corner; else both ends of the nearest edge.
pub fn shape_pick_plan(m: &Model, f: &crate::model::Floor, q: P2, reach: f64) -> Vec<P2> {
    let picked = f.shape_pick(q, reach);
    if picked.len() == 1 {
        return picked;
    }
    let off = |(a, b): &(P2, P2)| geom::dist_to_segment(q, *a, *b);
    let fold = m.shape_folds(f).into_iter().filter(|e| off(e) <= reach).min_by(|x, y| off(x).total_cmp(&off(y)));
    let edge = match *picked.as_slice() {
        [a, b] => Some((a, b)),
        _ => None,
    };
    match (edge, fold) {
        (Some(e), Some(g)) if off(&g) < off(&e) => vec![g.0, g.1],
        (None, Some(g)) => vec![g.0, g.1],
        _ => picked,
    }
}

/// What of floor `f`'s shape a click at pixel `at` picks in the 3D view through `cam`, as `Floor::shape_pick` does in plan,
/// within `reach` pixels: the nearest point or corner; else both ends of the nearest edge; else nothing.
pub fn shape_pick_3d(m: &Model, f: &crate::model::Floor, cam: &Camera, at: (f64, f64), reach: f64) -> Vec<P2> {
    let (handles, mut edges) = shape_handles(m, f);
    edges.extend(m.shape_folds(f));
    let q = P2(at.0, at.1);
    let shown = |p: P3| {
        let (x, y, z) = cam.project(p);
        (x.is_finite() && y.is_finite() && z.is_finite()).then_some(P2(x, y))
    };
    let near = handles.iter().filter_map(|(plan, p)| Some((*plan, shown(*p)?.dist(q)))).filter(|(_, d)| *d <= reach);
    if let Some((plan, _)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) {
        return vec![plan];
    }
    let lift = |plan: P2| handles.iter().find(|(h, _)| h.dist(plan) <= crate::model::TOL).map(|(_, p)| *p);
    let off = |(a, b): &(P2, P2)| Some(geom::dist_to_segment(q, shown(lift(*a)?)?, shown(lift(*b)?)?));
    edges
        .iter()
        .filter_map(|e| Some((*e, off(e)?)))
        .filter(|(_, d)| *d <= reach)
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .map_or_else(Vec::new, |((a, b), _)| vec![a, b])
}

/// A surface the line of sight through a pixel meets: the element it is of, the point it meets it at, and the surface's unit
/// normal, turned toward the camera. What the 3D view orbits about and zooms toward, and what its tools draw on (`workplane`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub id: Id,
    pub at: P3,
    pub normal: P3,
}

/// Where the line of sight through pixel `at` meets the plane of triangle `p`, element `id`'s: in perspective, in front of the eye.
pub(crate) fn surface_of(cam: &Camera, at: (f64, f64), id: Id, p: &[P3; 3]) -> Option<Surface> {
    let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    let on = cam.unproject(at);
    let eye = cam.eye();
    let (from, along) = match eye {
        Some(eye) => (eye, unit(sub(on, eye))),
        None => (on, mul(cam.axes().0, -1.0)),
    };
    let facing = dot(along, n);
    let t = dot(sub(p[0], from), n) / facing;
    let normal = if facing > 0.0 { mul(n, -1.0) } else { n };
    (facing.abs() > 1e-9 && t.is_finite() && (eye.is_none() || t > 0.0)).then(|| Surface { id, at: add(from, mul(along, t)), normal })
}

/// Where the line of sight through pixel `at` meets level `id`'s plane, of `levels` (each a level, its name and its plane's corners).
pub(crate) fn on_level(levels: &[(Id, String, [P3; 4])], cam: &Camera, at: (f64, f64), id: Id) -> Option<Surface> {
    let (.., c) = levels.iter().find(|(l, ..)| *l == id)?;
    surface_of(cam, at, id, &[c[0], c[1], c[2]])
}

impl Scene {
    /// The surface pixel `at` of `image`, a picture of this scene through `cam`, shows: a triangle's, or a level's plane where it
    /// shows the level's mark; none where it shows nothing, or a scan's point.
    pub fn surface_in(&self, image: &Image, cam: &Camera, at: (f64, f64)) -> Option<Surface> {
        let t = *image.hit.get(image.index(at.0, at.1)?)? as usize;
        match self.tris.get(t) {
            Some(tri) => surface_of(cam, at, tri.owner, &tri.p),
            None => on_level(&self.levels, cam, at, *image.owners.get(t)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_framing_members_top_and_bottom_are_one_face_each_and_two_members_never_share_one() {
        use crate::family::visibility::MEMBER;
        // A plate 2 m long and a stud standing on it: their triangles as a scene numbers their faces.
        let member = |ring: Vec<P2>, z0: f64, z1: f64| Solid::Prism {
            owner: 100002,
            color: Rgb(0, 0, 0),
            tex: 0,
            ring,
            bottom: Plane::flat(z0),
            top: Plane::flat(z1),
            curve: None,
            part: 0,
            vis: MEMBER,
        };
        let plate = member(vec![P2(0.0, 0.0), P2(2000.0, 0.0), P2(2000.0, 89.0), P2(0.0, 89.0)], 0.0, 38.0);
        let stud = member(vec![P2(0.0, 0.0), P2(38.0, 0.0), P2(38.0, 89.0), P2(0.0, 89.0)], 38.0, 2400.0);
        let mut tris = Vec::new();
        plate.tris(&mut tris);
        let n = tris.len();
        stud.tris(&mut tris);
        let planes = planes(&tris);
        let face = |range: std::ops::Range<usize>, z: f64| -> BTreeSet<usize> {
            range.filter(|i| tris[*i].p.iter().all(|p| (p[2] - z).abs() < 1e-9)).map(|i| planes[i]).collect()
        };
        assert_eq!(face(0..n, 38.0).len(), 1, "the plate's top is one face, no diagonal across it");
        assert_eq!(face(0..n, 0.0).len(), 1, "and its bottom");
        assert!(face(0..n, 38.0).is_disjoint(&face(n..tris.len(), 38.0)), "the stud's foot is no part of the plate's top");
    }

    #[test]
    fn a_grounds_texture_lies_in_plan_so_one_paving_runs_over_its_folds() {
        let tri = |p: [P3; 3]| Tri { p, owner: 100000, color: Rgb(0, 0, 0), tex: 0, curve: None, face: None, vis: 0, part: 0 };
        let flat = tri([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 1000.0, 0.0]]);
        // 30° up: still a ground, so the same plan's axes, and one paving over both.
        let graded = tri([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 1000.0, 577.0]]);
        assert_eq!(basis(&flat, 0.0)[..2], basis(&graded, 0.0)[..2], "a graded ground takes the plan's axes");
        // A wall's face keeps its own: across level in it, up it.
        let wall = tri([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 0.0, 1000.0]]);
        assert_ne!(basis(&flat, 0.0)[..2], basis(&wall, 0.0)[..2], "a wall's courses run level along it");
        // Turned by the element's pattern angle, degrees counter-clockwise, as `fill_pattern` draws it: the across axis
        // goes from east to north-east at 45°, and a wall is untouched by it.
        let [across, up, _] = basis(&flat, 45.0);
        assert!(across[0] > 0.70 && across[1] > 0.70 && across[2] == 0.0, "{across:?}");
        assert!(up[0] < -0.70 && up[1] > 0.70, "{up:?}");
        assert_eq!(basis(&wall, 45.0), basis(&wall, 0.0), "a wall's texture is the world's, not the pattern's");
    }

    #[test]
    fn a_shaped_grounds_top_faces_up_and_its_pattern_frame_reaches_the_triangles() {
        use crate::engine::Session;
        let mut s = Session::new();
        s.execute("fill_pattern", &serde_json::json!({"name": "Pavers", "target": "model", "lines": [{"angle": 0, "spacing": 1000}]}))
            .unwrap();
        s.execute(
            "material",
            &serde_json::json!({"name": "Pavers", "surface": "Pavers", "texture": {"kind": "tile", "size": [1000, 1000]}}),
        )
        .unwrap();
        s.execute(
            "type",
            &serde_json::json!({"category": "toposolid", "name": "Paved", "layers": [{"function": "finish", "material": "Pavers", "thickness": 300}]}),
        )
        .unwrap();
        let t = s
            .execute(
                "toposolid",
                &serde_json::json!({"type": "Paved", "boundary": [[0, 0], [10000, 0], [10000, 8000], [0, 8000]], "points": [[5000, 4000, 2000]]}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap_or_default();
        s.execute("modify", &serde_json::json!({"id": t, "pattern_angle": 30, "pattern_origin": [1000, 500]})).unwrap();
        // Its pattern frame reaches the scene, keyed by the element id its triangles carry.
        let scene = Scene::new(&s.model);
        assert_eq!(scene.frames.get(&t), Some(&[1000.0, 500.0, 30.0]));
        assert!(scene.tris.iter().any(|tri| tri.owner == t), "its triangles are its own");
        // Every top triangle faces up and every bottom one down, whatever way round its ring came: `prism` turns it out.
        // A flipped top would take a per-face frame and break the paving where the ground folds.
        let (mut up, mut down) = (0, 0);
        for solid in shaded(&s.model).into_iter().filter(|x| matches!(x, Solid::Slab { owner, .. } if *owner == t)) {
            for [a, b, c] in solid.triangles() {
                let n = unit(cross(sub(b, a), sub(c, a)));
                if n[2] > PAVED {
                    up += 1;
                } else if n[2] < -PAVED {
                    down += 1;
                }
            }
        }
        assert!(up > 0, "its top faces up");
        assert_eq!(up, down, "as many triangles facing up as down");
    }

    #[test]
    fn a_sections_scene_holds_what_can_show_and_its_picture_is_the_whole_scenes() {
        use crate::sample::tower::{Drawings, Plate, drawn};
        let m = drawn(Plate::SMALL, 3, Drawings { annotation: false, sheets: true }).unwrap();
        let whole = Scene::new(&m);
        let (solids, placed, boxes) = solids_and_extremes(&m);
        let solids = PreparedSolids::Owned(solids);
        let mut ranges: HashMap<Id, std::ops::Range<usize>> = HashMap::new();
        for (i, s) in solids.iter().enumerate() {
            ranges.entry(s.owner()).and_modify(|r| r.end = i + 1).or_insert(i..i + 1);
        }
        for name in ["North Elevation", "South Elevation", "East Elevation", "West Elevation", "Section A"] {
            let id = m
                .elements
                .iter()
                .find_map(|(id, e)| matches!(e, Element::Section(v) | Element::Elevation(v) if v.name == name).then_some(*id))
                .unwrap();
            let view = crate::render::section_fit(&m, id, 900, 600);
            let (cam, clip) = crate::render::section_camera(&m, id, view).unwrap();
            let look = Look::of(&m, id);
            let lean = Scene::section(&m, (&solids, &ranges, &placed, &boxes), &cam, &clip, &look);
            lean.cut_in(&cam, &clip, &[], &look).same_as(&whole.cut_in(&cam, &clip, &[], &look)).unwrap();
            // The furniture behind the facade, and the rooms' services, are left out.
            assert!(lean.tris.len() * 4 < whole.tris.len(), "{name}: {} of {} triangles", lean.tris.len(), whole.tris.len());
        }
    }

    #[test]
    fn a_flown_camera_turns_about_its_eye_and_moves_where_it_looks() {
        let near = |a: P3, b: P3| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        let cam = Camera::at([0.0, -10_000.0, 1_600.0], [0.0, 0.0, 1_600.0], 35.0, 800, 600);
        let eye = cam.eye().unwrap();
        // Turned: the eye stays where it stands, and it looks to its right (east, from looking north).
        let turned = cam.flown([0.0; 3], -90.0, 0.0);
        assert!(near(turned.eye().unwrap(), eye), "{:?} moved from {eye:?}", turned.eye());
        let looks = sub(turned.target, eye);
        assert!(looks[0] > 9_000.0 && looks[1].abs() < 1e-6, "looks along {looks:?}");
        // Looking up: the target rises above the eye.
        assert!(cam.flown([0.0; 3], 0.0, -20.0).target[2] > 1_600.0 + 1_000.0);
        // Forward 1 m, right 0.5 m and up 0.2 m: the eye and the target go together.
        let moved = cam.flown([1_000.0, 500.0, 200.0], 0.0, 0.0);
        assert!(near(moved.eye().unwrap(), [500.0, -9_000.0, 1_800.0]), "{:?}", moved.eye());
        assert!(near(moved.target, [500.0, 1_000.0, 1_800.0]), "{:?}", moved.target);
        assert!((moved.eye_distance().unwrap() - cam.eye_distance().unwrap()).abs() < 1e-6);
        // What isn't a number moves nothing.
        assert_eq!(cam.flown([f64::NAN, f64::INFINITY, 0.0], f64::NAN, 0.0), cam);
    }

    #[test]
    fn background_coverage_includes_geometry_without_a_named_face() {
        let image = Image {
            width: 2,
            height: 1,
            view_width: 2,
            view_height: 1,
            rgba: vec![255; 8],
            hit: Arc::new(vec![0, u32::MAX]),
            depth: Arc::new(vec![1.0, f32::INFINITY]),
            owners: Arc::new(vec![Id::MAX]),
            faces: Arc::new([""].into_iter().collect()),
            section_paint: None,
        };
        assert!(image.covered(0.0, 0.0));
        assert_eq!(image.face(0.0, 0.0), None);
        assert_eq!(image.pick(0.0, 0.0), None, "linked geometry is covered even though it cannot be picked");
        assert!(!image.covered(1.0, 0.0));
        assert!(!image.covered(-1.0, 0.0));
        assert!(!image.covered(2.0, 0.0));
    }

    #[test]
    fn a_picture_draws_every_point_up_to_its_budget_and_an_even_share_past_it() {
        assert_eq!((every(0), every(1), every(DRAWN)), (1, 1, 1));
        assert_eq!((every(DRAWN + 1), every(2 * DRAWN), every(5 * DRAWN - 1)), (2, 2, 5));
        assert!((1..=6).all(|k| (k * DRAWN + 7).div_ceil(every(k * DRAWN + 7)) <= DRAWN));
    }

    #[test]
    fn parallel_geometry_keeps_exact_triangle_order_and_ownership() {
        let m = crate::sample::highrise(3).unwrap();
        assert!(m.elements.len() >= 1000);
        let elements: Vec<_> = m.elements.iter().map(|(&id, e)| (id, e)).collect();
        let triangles = |solids: Vec<Solid>| {
            let mut tris = Vec::new();
            for solid in solids {
                solid.tris(&mut tris);
            }
            tris
        };
        assert_eq!(triangles(solids(&m)), triangles(solids_in(&m, &elements, None)));
    }

    #[test]
    fn tiled_raster_matches_serial_depth_picking_and_lighting_exactly() {
        let mut s = crate::engine::Session::new();
        s.script(crate::sample::SAMPLE).unwrap();
        let scene = Scene::new(&s.model);
        for (w, h) in [(1, 1), (513, 257), (800, 600)] {
            let cam = scene.fit(AZIMUTH, ELEVATION, w as u32, h as u32);
            let clip = Clip { near: 0.0, far: Some(5000.0), x: (10.0, w as f64 - 10.0), y: (10.0, h as f64 - 10.0) };
            for clipping in [None, Some(&clip)] {
                for transparent in [false, true] {
                    let front = vec![-1000.0; w * h];
                    let front = transparent.then_some(front.as_slice());
                    let buffers = || (vec![f32::NEG_INFINITY; w * h], vec![u32::MAX; w * h], vec![0.0; w * h]);
                    let (mut d, mut hit, mut l) = buffers();
                    let (mut rd, mut rh, mut rl) = buffers();
                    let keep = |t: &Tri| !t.owner.is_multiple_of(3);
                    let light = |i| Some([0.65 + (i % 7) as f64 * 0.01, 0.75, 0.95]);
                    scene.raster_reference((&cam, clipping, None), (w, h), keep, front, &light, (&mut rd, &mut rh, &mut rl));
                    scene.raster((&cam, clipping, None), (w, h), keep, front, &light, (&mut d, &mut hit, &mut l));
                    assert_eq!(d, rd, "depth {w}x{h}");
                    assert_eq!(hit, rh, "picking {w}x{h}");
                    assert_eq!(l, rl, "lighting {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn a_scaled_picture_keeps_the_view_and_a_half_one_picks_in_view_pixels() {
        let mut s = crate::engine::Session::new();
        s.script(crate::sample::SAMPLE).unwrap();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 400, 300);
        let look = Look::default();
        let full = scene.render_in(&cam, &[], &look);
        let same = scene.render_in_scaled(&cam, &[], &look, PictureScale::Full);
        same.same_as(&full).unwrap();
        let half = scene.render_in_scaled(&cam, &[], &look, PictureScale::Half);
        assert_eq!((half.width, half.height), (200, 150));
        assert_eq!((half.view_width, half.view_height), (400, 300), "the view's own size");
        assert!(!half.is_full());
        // The same view pixel finds the same element, though it maps to a pixel of the half picture.
        let at = (200.5, 150.5);
        assert_eq!(full.pick(at.0, at.1), half.pick(at.0, at.1));
        assert_eq!(full.covered(at.0, at.1), half.covered(at.0, at.1));
    }

    #[test]
    fn a_picture_on_every_core_is_the_picture_of_one_core() {
        let mut s = crate::engine::Session::new();
        s.script(crate::sample::SAMPLE).unwrap();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 700, 500);
        let look = Look::default();
        SERIAL_RENDERING.with(|serial| serial.set(true));
        let serial = scene.render_in(&cam, &[], &look);
        SERIAL_RENDERING.with(|serial| serial.set(false));
        let parallel = scene.render_in(&cam, &[], &look);
        assert_eq!(serial.rgba, parallel.rgba);
        assert_eq!(serial.hit, parallel.hit);
        assert_eq!(serial.depth, parallel.depth);
        assert_eq!(serial.owners, parallel.owners);
        assert_eq!(serial.faces, parallel.faces);
    }

    #[test]
    fn a_cancelled_picture_is_empty_not_half_drawn() {
        let mut s = crate::engine::Session::new();
        s.script(crate::sample::SAMPLE).unwrap();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 300, 200);
        let empty = scene.picture_cancellable(&cam, None, &[], &Look::default(), &|| true);
        assert_eq!((empty.width, empty.height), (1, 1));
        let half = scene.picture_cancellable_scaled(&cam, None, &[], &Look::default(), PictureScale::Half, &|| true);
        assert_eq!((half.width, half.height), (1, 1));
    }

    #[test]
    fn coplanar_triangles_share_a_plane_and_degenerate_ones_each_their_own() {
        let tri = |p: [P3; 3]| Tri { p, owner: 1, color: EDGE, tex: 0, curve: None, face: None, vis: 0, part: 0 };
        // A face's triangles a micron off its plane, as a file rounds them, are one plane;
        // triangles with no area are each their own, and many of them stay quick.
        let mut tris: Vec<Tri> = (0..200)
            .map(|k| {
                let (x, e) = (f64::from(k) * 100.0, f64::from(k % 7) * 1e-4);
                tri([[x, 0.0, 1000.0 + e], [x + 100.0, 0.0, 1000.0], [x, 100.0, 1000.0 - e]])
            })
            .collect();
        tris.extend((0..20_000).map(|k| tri([[f64::from(k), 0.0, 0.0]; 3])));
        let started = std::time::Instant::now();
        let ids = planes(&tris);
        assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}: a hang, not a slow machine", started.elapsed());
        assert!(ids.iter().take(200).all(|id| *id == ids[0]), "one plane");
        let degenerate: std::collections::BTreeSet<usize> = ids.iter().skip(200).copied().collect();
        assert_eq!(degenerate.len(), 20_000);
    }

    /// A cylinder of `n` sides standing on the origin, turned out: its `n` top triangles, its `n`
    /// bottom ones, then its `2n` sides. The last corner of a ring is a hair off the first, as a
    /// file's rounding leaves it. Four sides make a box.
    fn cylinder(n: usize, r: f64, h: f64) -> Vec<[P3; 3]> {
        let ring = |z: f64, k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::TAU / n as f64).sin_cos();
            [r * c, r * s, z]
        };
        let (mut top, mut bottom, mut sides) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..n {
            let (a, b, c, d) = (ring(0.0, k), ring(0.0, k + 1), ring(h, k), ring(h, k + 1));
            top.push([[0.0, 0.0, h], c, d]);
            bottom.push([[0.0, 0.0, 0.0], b, a]);
            sides.extend([[a, b, d], [a, d, c]]);
        }
        [top, bottom, sides].concat()
    }

    #[test]
    fn a_meshs_facets_that_turn_little_read_as_one_surface_and_its_creases_keep_their_edges() {
        let mesh = |owner, tris: Vec<[P3; 3]>| Solid::Mesh {
            owner,
            color: EDGE,
            tex: 0,
            caps: tris.len(),
            round: false,
            shared: false,
            cut: false,
            tris,
            vis: 0,
            part: 0,
        };
        // Each cylinder's planes: its sides one surface where they turn 20° or less at their edges,
        // else a plane to each side; and a plane to each cap, however many triangles make it.
        for (n, planes_of) in [(4, 6), (8, 10), (16, 18), (20, 3), (24, 3), (64, 3)] {
            let mut out = Vec::new();
            mesh(1, cylinder(n, 200.0, 450.0)).tris(&mut out);
            let ids = planes(&out);
            let (top, bottom, sides) = (&ids[..n], &ids[n..2 * n], &ids[2 * n..]);
            assert!(top.iter().all(|id| *id == top[0]) && bottom.iter().all(|id| *id == bottom[0]), "{n} sides: a cap is one plane");
            assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), planes_of, "{n} sides: {ids:?}");
            assert!(top[0] != bottom[0] && !sides.contains(&top[0]) && !sides.contains(&bottom[0]), "{n} sides: the caps keep their edges");
        }
        // Two forms of one element, one on the other, each its own surface where their facets touch.
        let n = 24;
        let mut out = Vec::new();
        for _ in 0..2 {
            mesh(1, cylinder(n, 200.0, 450.0)).tris(&mut out);
        }
        let ids = planes(&out);
        assert_ne!(ids[2 * n], ids[6 * n], "{ids:?}");
        // A mesh as big as a file may bring stays quick.
        let started = std::time::Instant::now();
        let mut out = Vec::new();
        mesh(1, cylinder(25_000, 200.0, 450.0)).tris(&mut out);
        let (ids, normals) = (planes(&out), corner_normals(&out));
        assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}: a hang, not a slow machine", started.elapsed());
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 3);
        assert_eq!(normals.iter().flatten().count(), 50_000, "its sides, and not its caps");
        // Corners that aren't numbers, and triangles with no area, join nothing, and don't crash it.
        let odd = [[[f64::NAN; 3]; 3], [[f64::INFINITY; 3]; 3], [[1e300, 0.0, 0.0], [-1e300, 1e300, 0.0], [0.0; 3]], [[0.0; 3]; 3]];
        let (curves, faces) = facets(&odd);
        assert!(curves.iter().all(Option::is_none));
        assert_eq!(faces, vec![None; 4]);
    }

    #[test]
    fn a_face_cut_into_triangles_is_one_face_and_a_square_beside_it_its_own() {
        // Two halves of one square, and a second square only in the same plane, five metres off.
        let a = [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [1000.0, 1000.0, 0.0]];
        let b = [[0.0, 0.0, 0.0], [1000.0, 1000.0, 0.0], [0.0, 1000.0, 0.0]];
        let c = [[5000.0, 0.0, 0.0], [6000.0, 0.0, 0.0], [6000.0, 1000.0, 0.0]];
        let d = [[5000.0, 0.0, 0.0], [6000.0, 1000.0, 0.0], [5000.0, 1000.0, 0.0]];
        let (curves, faces) = facets(&[a, b, c, d]);
        assert!(curves.iter().all(Option::is_none), "no bend, no curved surface");
        assert_eq!(faces[0], faces[1], "the halves of one square are one face");
        assert_eq!(faces[2], faces[3]);
        assert_ne!(faces[0], faces[2], "a square beside it is a face of its own, though one plane: {faces:?}");
    }

    #[test]
    fn a_faces_triangles_stay_one_face_however_they_are_wound_or_rounded() {
        // The two halves of one square: wound the same way, and one of them wound the other way.
        let up = [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [1000.0, 1000.0, 0.0]];
        let over = [[0.0, 0.0, 0.0], [1000.0, 1000.0, 0.0], [0.0, 1000.0, 0.0]];
        let flipped = [[0.0, 0.0, 0.0], [0.0, 1000.0, 0.0], [1000.0, 1000.0, 0.0]];
        for half in [over, flipped] {
            let (curves, faces) = facets(&[up, half]);
            assert!(curves.iter().all(Option::is_none), "no bend, no curved surface");
            assert_eq!(faces[0], faces[1], "{half:?} is the square's other half, not a face of its own");
        }
        // A corner a cell's edge falls between, within the weld: one face.
        let a = [[0.0005, 0.0005, 0.0], [1000.0005, 0.0005, 0.0], [1000.0005, 1000.0005, 0.0]];
        let b = [[0.0004, 0.0004, 0.0], [1000.0004, 0.0004, 0.0], [500.0, 1000.0004, 0.0]];
        let (_, faces) = facets(&[a, b]);
        assert_eq!(faces[0], faces[1], "within a micron the corner is one: {faces:?}");
        // Five times the weld apart: two faces, as the wire pass draws the crack too.
        let c = [[0.005, 0.005, 0.0], [1000.005, 0.005, 0.0], [1000.005, 1000.005, 0.0]];
        let d = [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [500.0, 1000.0, 0.0]];
        let (_, faces) = facets(&[c, d]);
        assert_ne!(faces[0], faces[1], "a crack wider than the weld is two faces: {faces:?}");
    }

    use crate::engine::Session;

    /// The 8 x 6 m box of 200 mm walls on Level 1 (walls 3 south, 4 east, 5 north, 6 west), a door
    /// (7) in the south wall, a window (8) in the east one, and a floor (9).
    fn house() -> Session {
        let mut s = Session::new();
        s.script(
            r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               door {"at": [2000, 0]}
               window {"at": [8000, 3000]}
               floor {}"#,
        )
        .unwrap();
        s
    }

    fn view(s: &Session) -> (Camera, Image) {
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 400, 300);
        let img = scene.render(&cam, &[]);
        (cam, img)
    }

    fn at(cam: &Camera, p: P3) -> (f64, f64) {
        let (x, y, _) = cam.project(p);
        (x, y)
    }

    #[test]
    fn each_pixel_shows_the_nearest_surface_and_the_element_it_belongs_to() {
        let s = house();
        let (cam, img) = view(&s);
        let pick = |p: P3| {
            let (x, y) = at(&cam, p);
            img.pick(x, y)
        };
        assert_eq!(pick([5000.0, -100.0, 1500.0]), Some(100002), "the south wall's outer face");
        assert_eq!(pick([2000.0, -25.0, 1000.0]), Some(100006), "the door, seen through its opening");
        assert_eq!(pick([8025.0, 3000.0, 1650.0]), Some(100007), "the window's glass");
        assert_eq!(pick([2000.0, 4500.0, 0.0]), Some(100008), "the floor, seen over the walls");
        assert_eq!(pick([4000.0, 1000.0, 0.0]), Some(100002), "the floor behind the south wall: the wall hides it");
        assert_eq!(img.pick(1.0, 1.0), None, "the background");
    }

    #[test]
    fn faces_shade_evenly_and_edges_mark_where_they_meet() {
        let s = house();
        let (cam, img) = view(&s);
        let color = |p: P3| {
            let (x, y) = at(&cam, p);
            img.color(x, y)
        };
        // Along the south wall's face past the door: one shade, no seams from the triangles under it.
        let row: Vec<Rgb> = (0..20).map(|i| color([3000.0 + 140.0 * f64::from(i), -100.0, 1800.0])).collect();
        assert!(row.iter().all(|c| *c == row[0]) && row[0] != EDGE, "{row:?}");
        // Over the corner where the south and east walls overlap, their tops make one face: zoomed in
        // on it, across it, away from its outer edges.
        let close = cam.zoom(4.0, at(&cam, [8000.0, 0.0, 3000.0]));
        let img4 = Scene::new(&s.model).render(&close, &[]);
        let top: Vec<Rgb> = (0..9)
            .map(|i| {
                let (x, y) = at(&close, [7860.0 + 20.0 * f64::from(i), 40.0, 3000.0]);
                img4.color(x, y)
            })
            .collect();
        assert!(top.iter().all(|c| *c == top[0]) && top[0] != EDGE, "{top:?}");
        // Where the south wall's top meets its face, an edge.
        let (x, y) = at(&cam, [5000.0, -100.0, 3000.0]);
        let near: Vec<Rgb> = [-1.0, 0.0, 1.0].iter().flat_map(|dx| [-1.0, 0.0, 1.0].map(|dy| img.color(x + dx, y + dy))).collect();
        assert!(near.contains(&EDGE), "{near:?}");
    }

    /// A session whose one component is a post: a mesh form, a cylinder of 24 sides, 400 mm across and a metre tall.
    fn post() -> Session {
        let mut s = Session::new();
        let post = serde_json::json!({"name": "Post", "types": {"A": {}}, "forms": [{"mesh": cylinder(24, 200.0, 1000.0)}]});
        s.execute("family", &post).unwrap();
        s.execute("component", &serde_json::json!({"family": "Post", "at": [0, 0]})).unwrap();
        s
    }

    /// A session whose one component is a form of two 1 m squares in the same plane, five metres apart.
    fn pair() -> Session {
        let square = |x: f64| {
            let (a, b, c, d) = ([x, 0.0, 0.0], [x + 1000.0, 0.0, 0.0], [x + 1000.0, 1000.0, 0.0], [x, 1000.0, 0.0]);
            vec![[a, b, c], [a, c, d]]
        };
        let mut s = Session::new();
        let mesh = [square(0.0), square(5000.0)].concat();
        let pair = serde_json::json!({"name": "Pair", "types": {"A": {}}, "forms": [{"mesh": mesh}]});
        s.execute("family", &pair).unwrap();
        s.execute("component", &serde_json::json!({"family": "Pair", "at": [0, 0]})).unwrap();
        s
    }

    #[test]
    fn two_coplanar_faces_of_one_mesh_are_picked_apart_and_a_curves_side_stays_whole() {
        let s = pair();
        let scene = Scene::new(&s.model);
        let look = Look::of_3d(&s.model);
        let cam = Camera { azimuth: -60.0, elevation: 30.0, scale: 0.1, target: [3000.0, 500.0, 0.0], width: 800, height: 600, lens: None };
        let left = scene.face_at(&cam, at(&cam, [500.0, 500.0, 0.0]), &look).expect("the left square");
        let right = scene.face_at(&cam, at(&cam, [5500.0, 500.0, 0.0]), &look).expect("the right square");
        assert_eq!(left.tris.len(), 2, "only the square clicked: {left:?}");
        assert_eq!(right.tris.len(), 2, "only the square clicked: {right:?}");
        assert!(left.tris.iter().flatten().all(|p| p[0] < 2000.0), "{left:?}");
        assert!(right.tris.iter().flatten().all(|p| p[0] > 3000.0), "{right:?}");
        // A post's side is still one surface across its 24 facets, and its cap one face.
        let s = post();
        let scene = Scene::new(&s.model);
        let look = Look::of_3d(&s.model);
        let cam =
            Camera { azimuth: AZIMUTH, elevation: ELEVATION, scale: 0.1, target: [0.0, 0.0, 500.0], width: 800, height: 600, lens: None };
        let side = scene.face_at(&cam, at(&cam, [200.0, 0.0, 500.0]), &look).expect("the side");
        assert_eq!(side.tris.len(), 48, "its 24 facets, each cut in two: {side:?}");
        let cap = scene.face_at(&cam, at(&cam, [0.0, 0.0, 1000.0]), &look).expect("the top");
        assert_eq!(cap.tris.len(), 24, "one face, however many triangles: {cap:?}");
    }

    /// The most any channel moves between neighbours along `colors`.
    fn step(colors: &[Rgb]) -> u8 {
        colors.windows(2).map(|w| w[0].0.abs_diff(w[1].0).max(w[0].1.abs_diff(w[1].1)).max(w[0].2.abs_diff(w[1].2))).max().unwrap_or(0)
    }

    #[test]
    fn a_curves_corners_take_the_normals_of_the_surface_they_are_on() {
        let n = 24;
        let mut out = Vec::new();
        Solid::Mesh {
            owner: 1,
            color: EDGE,
            tex: 0,
            caps: 0,
            round: false,
            shared: false,
            cut: false,
            tris: cylinder(n, 200.0, 450.0),
            vis: 0,
            part: 0,
        }
        .tris(&mut out);
        let normals = corner_normals(&out);
        // Its caps are flat faces: none. Each corner of its sides points straight out from the axis, the top
        // ones as the bottom ones (two triangles meet at some corners, one at others).
        assert!(normals[..2 * n].iter().all(Option::is_none));
        for (t, ns) in out[2 * n..].iter().zip(&normals[2 * n..]) {
            for (p, v) in t.p.iter().zip(ns.as_deref().unwrap()) {
                assert!(dot(*v, unit([p[0], p[1], 0.0])) > 1.0 - 1e-9, "{p:?} {v:?}");
            }
        }
        // A cone on it, a surface of its own: the ring they share keeps a step, the sides' corners
        // level and the cone's tilted up, its apex straight up.
        let ring = |k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::TAU / n as f64).sin_cos();
            [200.0 * c, 200.0 * s, 450.0]
        };
        let mut roofed = cylinder(n, 200.0, 450.0);
        roofed.extend((0..n).map(|k| [ring(k), ring(k + 1), [0.0, 0.0, 850.0]]));
        let mut out = Vec::new();
        Solid::Mesh { owner: 1, color: EDGE, tex: 0, caps: 0, round: false, shared: false, cut: false, tris: roofed, vis: 0, part: 0 }
            .tris(&mut out);
        let normals = corner_normals(&out);
        let normal = |i: usize| normals[i].as_deref().unwrap();
        assert!((2 * n..4 * n).all(|i| normal(i).iter().all(|v| v[2].abs() < 1e-9)));
        assert!((4 * n..5 * n).all(|i| normal(i)[0][2] > 0.4 && normal(i)[1][2] > 0.4 && normal(i)[2][2] > 1.0 - 1e-9));
        // Triangles with corners that aren't numbers, or no area, have none, and don't crash it.
        let odd = |p: [P3; 3]| Tri { p, owner: 1, color: EDGE, tex: 0, curve: Some((1, 0)), face: None, vis: 0, part: 0 };
        let odd = [
            odd([[f64::NAN; 3]; 3]),
            odd([[f64::INFINITY; 3]; 3]),
            odd([[0.0; 3]; 3]),
            odd([[1e300, 0.0, 0.0], [-1e300, 1e300, 0.0], [0.0; 3]]),
        ];
        assert!(corner_normals(&odd).iter().all(Option::is_none));
    }

    #[test]
    fn a_curve_shades_smoothly_across_its_facets_and_a_flat_face_in_one_shade() {
        let s = post();
        let mut scene = Scene::new(&s.model);
        // Its shading, not the levels' planes.
        scene.levels.clear();
        let cam = scene.fit(AZIMUTH, ELEVATION, 800, 600);
        let img = scene.render(&cam, &[]);
        // Across its side, edge to edge: no step between neighbours bigger than a level, though it does change.
        let (x, y) = at(&cam, [0.0, 0.0, 500.0]);
        let reach = (190.0 * cam.scale) as i32;
        let across: Vec<Rgb> = (-reach..=reach).map(|dx| img.color(x.floor() + f64::from(dx) + 0.5, y)).collect();
        let (first, last) = (across[0], across[across.len() - 1]);
        assert!(step(&across) <= 1 && step(&[first, last]) > 15, "{} px, a step of {}, {first:?} to {last:?}", across.len(), step(&across));
        // Across its top, one shade.
        let (x, y) = at(&cam, [0.0, 0.0, 1000.0]);
        let top: Vec<Rgb> = (-40..=40).map(|dx| img.color(x.floor() + f64::from(dx) + 0.5, y)).collect();
        assert!(top.iter().all(|c| *c == top[0]), "{top:?}");
    }

    #[test]
    fn a_curve_shades_as_its_own_facets_would_to_within_their_turn_whichever_side_is_seen() {
        // An open tube: the far wall of it is seen from inside, its normals turned away.
        let mut s = Session::new();
        let tube = serde_json::json!({"name": "Tube", "types": {"A": {}}, "forms": [{"mesh": cylinder(24, 200.0, 1000.0)[48..]}]});
        s.execute("family", &tube).unwrap();
        s.execute("component", &serde_json::json!({"family": "Tube", "at": [0, 0]})).unwrap();
        let (smooth, mut flat) = (Scene::new(&s.model), Scene::new(&s.model));
        flat.smooth.clear();
        let cam = smooth.fit(AZIMUTH, ELEVATION, 800, 600);
        let (a, b) = (smooth.render(&cam, &[]), flat.render(&cam, &[]));
        let apart: Vec<u8> = a.rgba.iter().zip(&b.rgba).map(|(x, y)| x.abs_diff(*y)).collect();
        assert!(apart.iter().max().is_some_and(|d| (1..=6).contains(d)), "{:?}", apart.iter().max());
    }

    #[test]
    fn a_curved_wall_shades_smoothly_along_its_face() {
        let mut s = Session::new();
        s.script(r#"wall {"points": [[0, 0], [4000, 0]], "arc": 180}"#).unwrap();
        let mut scene = Scene::new(&s.model);
        scene.levels.clear();
        let cam = scene.fit(AZIMUTH, ELEVATION, 800, 600);
        let img = scene.render(&cam, &[]);
        // Along its face at mid-height, between its ends: the row's pixels that show the wall.
        let (_, y) = at(&cam, [2000.0, -2000.0, 1500.0]);
        let shown: Vec<i32> = (0..800).filter(|px| img.pick(f64::from(*px) + 0.5, y.floor() + 0.5).is_some()).collect();
        let (lo, hi) = (shown.iter().min().unwrap() + 6, shown.iter().max().unwrap() - 6);
        let along: Vec<Rgb> = (lo..=hi).map(|px| img.color(f64::from(px) + 0.5, y.floor() + 0.5)).collect();
        let (first, last) = (along[0], along[along.len() - 1]);
        assert!(
            along.len() > 200 && step(&along) <= 1 && step(&[first, last]) > 8,
            "{} px, a step of {}, {first:?} to {last:?}",
            along.len(),
            step(&along)
        );
    }

    #[test]
    fn an_imported_curve_shows_no_facet_lines_and_keeps_the_edge_of_its_rim() {
        let s = post();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 800, 600);
        let img = scene.render(&cam, &[]);
        // Across its side at mid-height, every pixel from one edge of it to the other.
        let (x, y) = at(&cam, [0.0, 0.0, 500.0]);
        let reach = (190.0 * cam.scale) as i32;
        let across: Vec<Rgb> = (-reach..=reach).map(|dx| img.color(x.floor() + f64::from(dx) + 0.5, y)).collect();
        assert!(!across.contains(&EDGE), "{across:?}");
        // Where its top meets its side, nearest the camera, an edge.
        let (x, y) = at(&cam, [141.0, -141.0, 1000.0]);
        let rim: Vec<Rgb> = (-3..=3).map(|dy| img.color(x, y + f64::from(dy))).collect();
        assert!(rim.contains(&EDGE), "{rim:?}");
    }

    #[test]
    fn a_family_door_and_window_show_their_forms_in_the_wall_and_mirror_with_their_flips() {
        let mut s = house();
        s.script(
            r#"delete {"ids": [100006, 100007]}
               door {"at": [2000, 0], "family": "Single Door", "type": "800 x 2100"}
               window {"at": [8000, 3000], "family": "Fixed Window", "type": "600 x 900"}"#,
        )
        .unwrap();
        // The door and the window are 10 and 11 now (9 is the floor).
        let (door, window) = (100009, 100010);
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 1600, 1200);
        let pick_at = |cam: &Camera, img: &Image, p: P3| {
            let (x, y) = at(cam, p);
            img.pick(x, y)
        };
        let near = |p: P3| {
            let close = cam.zoom(6.0, at(&cam, p));
            let img = scene.render(&close, &[]);
            pick_at(&close, &img, p)
        };
        // Seen through the opening: the leaf's face (40 thick, in the middle of the wall), a jamb of the frame, a handle.
        assert_eq!(near([2000.0, -20.0, 1000.0]), Some(door), "the leaf");
        assert_eq!(near([1625.0, -100.0, 1000.0]), Some(door), "the jamb");
        assert_eq!(near([2250.0, -75.0, 1015.0]), Some(door), "the handle, 55 proud of the leaf");
        // The window's glass is 6 thick, in the middle of its wall, and not what a classic window's 50 mm panel is.
        assert_eq!(near([8003.0, 3000.0, 1550.0]), Some(window), "the glass");
        assert_eq!(near([5000.0, -100.0, 1500.0]), Some(100002), "the wall beside them");
        // Its hinge side's jamb is still there, on the other jamb's side, once flipped.
        run_flip(&mut s);
        let scene = Scene::new(&s.model);
        let close = cam.zoom(6.0, at(&cam, [2000.0, -20.0, 1000.0]));
        let img = scene.render(&close, &[]);
        // The handle moved to the other side of the leaf: where it was is only the leaf's face now.
        assert_eq!(pick_at(&close, &img, [1750.0, -75.0, 1015.0]), Some(door), "the handle on the other side");
    }

    fn run_flip(s: &mut Session) {
        s.execute("modify", &serde_json::json!({"id": 100009, "flip_hand": true})).unwrap();
    }

    /// The house with its walls of two layers: brick on the left of each, and a block to its right.
    fn brick_house() -> Session {
        let mut s = house();
        s.script(
            r#"type {"category": "wall", "name": "Brick wall", "layers": [{"function": "finish", "material": "Brick", "thickness": 100}, {"function": "structure", "material": "Concrete block", "thickness": 100}]}
               modify {"ids": [100002, 100003, 100004, 100005], "type": "Brick wall"}"#,
        )
        .unwrap();
        s
    }

    #[test]
    fn a_glass_layer_lets_what_is_behind_a_wall_show_through_in_a_plain_view() {
        let build = |layer: &str, columns: bool| {
            let mut s = Session::new();
            s.script(&format!(
                r#"type {{"category": "wall", "name": "Curtain", "layers": [{{"function": "structure", "material": "{layer}", "thickness": 100}}]}}
                   wall {{"points": [[0,0],[8000,0]], "type": "Curtain"}}"#
            ))
            .unwrap();
            if columns {
                s.script("column {\"at\": [3500, -900]}\ncolumn {\"at\": [3500, 900]}").unwrap();
            }
            s
        };
        let (glass, plain_wall) = (build("Glass", true), build("Concrete block", true));
        // One camera for all four, so the pictures line up.
        let cam = Scene::new(&glass.model).fit(AZIMUTH, ELEVATION, 400, 300);
        let render = |s: &Session| {
            let img = Scene::new(&s.model).render(&cam, &[]);
            let wall = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id);
            (img, wall)
        };
        let (g, gw) = render(&glass);
        let (o, ow) = render(&plain_wall);
        let (g0, _) = render(&build("Glass", false));
        let (o0, _) = render(&build("Concrete block", false));
        let covered =
            |img: &Image, wall| (0..400 * 300).filter(|i| img.pick((i % 400) as f64, (i / 400) as f64) == wall).collect::<Vec<_>>();
        let differs =
            |a: &Image, b: &Image, px: &[usize]| px.iter().filter(|i| a.rgba[**i * 4..**i * 4 + 3] != b.rgba[**i * 4..**i * 4 + 3]).count();
        let (gc, oc) = (covered(&g, gw), covered(&o, ow));
        assert!(gc.len() > 300 && oc.len() > 300);
        assert!(differs(&g, &g0, &gc) > 50, "a column behind the glass shows through it");
        let (seen, not) = (differs(&g, &g0, &gc), differs(&o, &o0, &oc));
        assert!(not * 10 < seen, "and not through an opaque wall: {not} against {seen} pixels");
    }

    /// A height in the middle of a brick course (each 75 mm), up a wall.
    const COURSE: f64 = 1537.5;

    /// The view of `s` from the default angle, a picture 1600 by 1200 centred on `target`, `scale` px to the mm.
    fn closeup(s: &Session, target: P3, scale: f64) -> (Scene, Camera) {
        let scene = Scene::new(&s.model);
        let cam = Camera { target, scale, ..scene.fit(AZIMUTH, ELEVATION, 1600, 1200) };
        (scene, cam)
    }

    /// The colours along the north wall's face toward the house (its brick), from `x0` to `x1` mm at 1537.5 up (the middle of a course: 1500 is
    /// a joint), seen close up.
    fn along_the_brick(s: &Session, x0: f64, x1: f64, n: i32) -> Vec<Rgb> {
        let (scene, close) = closeup(s, [4000.0, 5900.0, COURSE], 0.8);
        let img = scene.render(&close, &[]);
        (0..n)
            .map(|i| {
                let (x, y) = at(&close, [x0 + (x1 - x0) * f64::from(i) / f64::from(n - 1), 5900.0, COURSE]);
                img.color(x, y)
            })
            .collect()
    }

    #[test]
    fn a_textured_material_varies_over_its_faces_at_its_real_size_and_none_is_one_shade() {
        let mut s = brick_house();
        let row = along_the_brick(&s, 3200.0, 4800.0, 120);
        let distinct: BTreeSet<(u8, u8, u8)> = row.iter().map(|c| (c.0, c.1, c.2)).collect();
        assert!(distinct.len() > 8, "bricks and joints: {} colours", distinct.len());
        assert!(row.iter().all(|c| c.0 > c.2), "brick red and the mortar's cream, never blue: {:?}", &row[..4]);
        // Its tile is 900 mm across: what's at one point is at the next, a tile along, within a level or two.
        let (a, b) = (along_the_brick(&s, 3300.0, 3300.0 + 1e-9, 2), along_the_brick(&s, 4200.0, 4200.0 + 1e-9, 2));
        let near = |p: Rgb, q: Rgb| p.0.abs_diff(q.0) <= 4 && p.1.abs_diff(q.1) <= 4 && p.2.abs_diff(q.2) <= 4;
        assert!(near(a[0], b[0]), "{:?} {:?}", a[0], b[0]);
        // A size of half that, and the pattern repeats twice as often: now a half tile along is the same.
        s.execute("material", &serde_json::json!({"name": "Brick", "texture": {"size": [450, 300]}})).unwrap();
        let (c, d) = (along_the_brick(&s, 3300.0, 3300.0 + 1e-9, 2), along_the_brick(&s, 3750.0, 3750.0 + 1e-9, 2));
        assert!(near(c[0], d[0]), "{:?} {:?}", c[0], d[0]);
        // Without its texture, one shade along the whole face, as before.
        s.execute("material", &serde_json::json!({"name": "Brick", "texture": null})).unwrap();
        let plain = along_the_brick(&s, 3200.0, 4800.0, 120);
        assert!(plain.iter().all(|c| *c == plain[0]), "{:?}", &plain[..4]);
        // The same wall in a section is paper and line, as it was: a texture is for the shaded view.
        s.execute("material", &serde_json::json!({"name": "Brick", "texture": {"kind": "brick"}})).unwrap();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 400, 300);
        let clip = Clip { near: f64::MAX, far: None, x: (0.0, 400.0), y: (0.0, 300.0) };
        let cut = scene.cut(&cam, &clip, &[]);
        assert!(cut.rgba.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]), "grey, never a colour");
    }

    /// A PNG file whose left half is red and whose right half is blue, in the scratch folder.
    fn halves(name: &str) -> String {
        let (w, h) = (64u32, 8u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|k| if k % w < w / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let png = tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h).unwrap()).unwrap().encode_png().unwrap();
        let path = std::env::temp_dir().join(format!("bimcraft-{name}-{}.png", std::process::id()));
        std::fs::write(&path, png).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_picture_made_a_texture_lies_on_the_floor_as_laid_and_paint_gives_a_face_its_own_material() {
        let mut s = house();
        let path = halves("floor");
        // A floor of a material textured with the picture: a tile of 1000 by 1000 mm, red where x is under 500 from a metre's mark.
        s.script(&format!(
            r##"material {{"name": "Stripes", "color": "#808080", "texture": {{"kind": "image", "path": {path:?}, "size": [1000, 1000]}}}}
               type {{"category": "floor", "name": "Striped", "layers": [{{"material": "Stripes", "thickness": 200}}]}}
               delete {{"ids": [100008]}}
               floor {{"type": "Striped"}}"##
        ))
        .unwrap();
        // Seen from over the house's south-east, a floor point is hidden by the south wall unless it's over 3.7 m north of it, and by
        // the east wall unless it's over 3.7 m west of it: these, 4500 north and 1250 to 3750 east, aren't.
        let (scene, close) = closeup(&s, [2500.0, 4500.0, 0.0], 0.4);
        let img = scene.render(&close, &[]);
        let at_floor = |x: f64| {
            let (px, py) = at(&close, [x, 4500.0, 0.0]);
            img.color(px, py)
        };
        let (red, blue) = (|c: Rgb| i32::from(c.0) - i32::from(c.2), |c: Rgb| i32::from(c.2) - i32::from(c.0));
        for x in [1250.0, 2250.0, 3250.0] {
            let c = at_floor(x);
            assert!(red(c) > 80, "{x}: red, {c:?}");
        }
        for x in [1750.0, 2750.0, 3750.0] {
            let c = at_floor(x);
            assert!(blue(c) > 80, "{x}: blue, {c:?}");
        }
        // Moved by 500 mm, the halves swap; the picture itself is the project's, once.
        s.execute("material", &serde_json::json!({"name": "Stripes", "texture": {"offset": [500, 0]}})).unwrap();
        let (scene, close) = closeup(&s, [2500.0, 4500.0, 0.0], 0.4);
        let img = scene.render(&close, &[]);
        let (px, py) = at(&close, [3250.0, 4500.0, 0.0]);
        let c = img.color(px, py);
        assert!(blue(c) > 80, "blue now: {c:?}");
        assert_eq!(s.model.images.len(), Session::new().model.images.len() + 1);
        std::fs::remove_file(path).unwrap();
        // Paint: the face of a wall toward the house (the exterior of these walls, drawn the way round they are) in a material
        // of its own; the face away from it, the other.
        let mut s = brick_house();
        s.execute("paint", &serde_json::json!({"ids": [100004], "face": "exterior", "material": "Timber"})).unwrap();
        let (scene, close) = closeup(&s, [4000.0, 5900.0, COURSE], 0.8);
        let img = scene.render(&close, &[]);
        let (x, y) = at(&close, [4000.0, 5900.0, COURSE]);
        assert_eq!((img.pick(x, y), img.face(x, y)), (Some(100004), Some("exterior")));
        let row: Vec<Rgb> = (0..60).map(|i| img.color(at(&close, [3200.0 + 25.0 * f64::from(i), 5900.0, COURSE]).0, y)).collect();
        // Timber's tan, in boards (a gap between two, a joint along one, darker): where brick was red.
        let tan = row.iter().filter(|c| i32::from(c.0) - i32::from(c.2) > 30 && u32::from(c.1) * 100 > u32::from(c.0) * 70).count();
        assert!(tan >= 50 && row.iter().all(|c| c.0 >= c.2), "{tan} of 60 tan: {:?}", &row[..3]);
        // The outer face of the south wall is on its interior (a wall's exterior is to the left of its start to its end), and the
        // floor and the sky have faces of their own or none.
        let far = scene.fit(AZIMUTH, ELEVATION, 1600, 1200);
        let seen = scene.render(&far, &[]);
        let (fx, fy) = at(&far, [4000.0, -100.0, 1500.0]);
        assert_eq!((seen.pick(fx, fy), seen.face(fx, fy)), (Some(100002), Some("interior")));
        assert_eq!(seen.face(1.0, 1.0), None, "the sky");
        let top = at(&far, [4000.0, 4500.0, 0.0]);
        assert_eq!((seen.pick(top.0, top.1), seen.face(top.0, top.1)), (Some(100008), Some("top")), "the floor's");
    }

    #[test]
    fn paint_changes_only_the_face_it_names() {
        let mut s = brick_house();
        let before = Scene::new(&s.model);
        s.execute("paint", &serde_json::json!({"ids": [100004], "face": "exterior", "material": "Timber"})).unwrap();
        let after = Scene::new(&s.model);
        let timber = s.model.materials["Timber"].color;
        assert_eq!(before.tris.len(), after.tris.len());
        let (mut painted, mut kept) = (0, 0);
        for (i, (a, b)) in before.tris.iter().zip(after.tris.iter()).enumerate() {
            if a.owner == 100004 && after.faces.get(i) == Some("exterior") {
                assert_eq!(b.color, Rgb(timber[0], timber[1], timber[2]), "triangle {i}");
                painted += 1;
            } else {
                assert_eq!(
                    (a.color, a.tex),
                    (b.color, b.tex),
                    "triangle {i}: the {:?} face of {} keeps what it was",
                    after.faces.get(i).unwrap_or(""),
                    a.owner
                );
                kept += usize::from(a.owner == 100004);
            }
        }
        assert!(painted > 0 && kept > 0, "{painted} painted, {kept} left of the wall's others");
    }

    #[test]
    fn a_texture_on_a_wall_runs_across_to_the_right_of_someone_looking_at_its_face_from_outside() {
        let mut s = house();
        let path = halves("wall");
        // Red where x is under 500 from a metre's mark, laid on the south wall's outer face: its face looks south, so across is east.
        s.script(&format!(
            r##"material {{"name": "Stripes", "color": "#808080", "texture": {{"kind": "image", "path": {path:?}, "size": [1000, 1000]}}}}
               paint {{"ids": [100002], "face": "interior", "material": "Stripes"}}"##
        ))
        .unwrap();
        let scene = Scene::new(&s.model);
        let far = scene.fit(AZIMUTH, ELEVATION, 1600, 1200);
        let img = scene.render(&far, &[]);
        let colour = |x: f64| {
            let (px, py) = at(&far, [x, -100.0, 1500.0]);
            let c = img.color(px, py);
            i32::from(c.0) - i32::from(c.2)
        };
        for x in [4250.0, 5250.0, 6250.0] {
            assert!(colour(x) > 80, "{x}: red");
        }
        for x in [4750.0, 5750.0, 6750.0] {
            assert!(colour(x) < -80, "{x}: blue");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn tinted_elements_show_in_their_tint() {
        let s = house();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 400, 300);
        let (x, y) = at(&cam, [5000.0, -100.0, 1500.0]);
        let plain = scene.render(&cam, &[]).color(x, y);
        let tinted = scene.render(&cam, &[(100002, Rgb(37, 99, 235))]).color(x, y);
        assert!(plain.2 <= plain.0 && tinted.2 > tinted.0 + 40, "{plain:?} {tinted:?}");
    }

    #[test]
    fn the_camera_fits_the_model_and_orbits_pans_and_zooms() {
        let s = house();
        let cam = Scene::new(&s.model).fit(AZIMUTH, ELEVATION, 400, 300);
        for (x, y) in [(0.0, 0.0), (8000.0, 0.0), (8000.0, 6000.0), (0.0, 6000.0)] {
            for z in [0.0, 3000.0] {
                let (px, py) = at(&cam, [x, y, z]);
                assert!((0.0..400.0).contains(&px) && (0.0..300.0).contains(&py), "[{x}, {y}, {z}] at {px}, {py}");
            }
        }
        // Orbiting turns about the target, which stays in the middle of the image.
        let turned = cam.orbit(90.0, 100.0);
        assert_eq!((turned.azimuth, turned.elevation), (45.0, 89.0), "never quite straight down");
        let (x, y) = at(&turned, turned.target);
        assert!((x - 200.0).abs() < 1e-9 && (y - 150.0).abs() < 1e-9);
        // A pan carries the point under one pixel to another; a zoom keeps the point under the cursor.
        let p = cam.unproject((100.0, 80.0));
        let (x, y) = at(&cam.pan((100.0, 80.0), (150.0, 120.0)), p);
        assert!((x - 150.0).abs() < 1e-6 && (y - 120.0).abs() < 1e-6);
        let zoomed = cam.zoom(2.0, (100.0, 80.0));
        let (x, y) = at(&zoomed, p);
        assert!((x - 100.0).abs() < 1e-6 && (y - 80.0).abs() < 1e-6 && zoomed.scale == cam.scale * 2.0);
    }

    #[test]
    fn a_perspective_camera_sees_the_nearer_of_two_like_things_larger_and_orbits_pans_and_zooms_as_ever() {
        let s = house();
        let scene = Scene::new(&s.model);
        let flat = scene.fit(AZIMUTH, ELEVATION, 400, 300);
        let cam = scene.fit_from(Camera { lens: Some(LENS), ..flat }, &Look::default());
        // All the house is in the picture, and the eye stands back from the target as far as the lens and scale say.
        for (x, y) in [(0.0, 0.0), (8000.0, 0.0), (8000.0, 6000.0), (0.0, 6000.0)] {
            for z in [0.0, 3000.0] {
                let (px, py) = at(&cam, [x, y, z]);
                assert!((0.0..400.0).contains(&px) && (0.0..300.0).contains(&py), "[{x}, {y}, {z}] at {px}, {py}");
            }
        }
        let d = cam.eye_distance().unwrap();
        assert!((d - 400.0 * LENS / FILM / cam.scale).abs() < 1e-6);
        assert_eq!(flat.eye_distance(), None, "a parallel view has no eye");
        // The south-east corner is nearer the eye than the north-west one: its 3 m of height is longer in the picture.
        let tall = |x: f64, y: f64| at(&cam, [x, y, 0.0]).1 - at(&cam, [x, y, 3000.0]).1;
        assert!(tall(8000.0, 0.0) > tall(0.0, 6000.0) * 1.1, "{} {}", tall(8000.0, 0.0), tall(0.0, 6000.0));
        let even = |x: f64, y: f64| at(&flat, [x, y, 0.0]).1 - at(&flat, [x, y, 3000.0]).1;
        assert!((even(8000.0, 0.0) - even(0.0, 6000.0)).abs() < 1e-9, "parallel, they are as long");
        // Nearer is larger in depth, and a pixel's depth gives back the point it shows.
        let (near, far) = (cam.project([8000.0, 0.0, 0.0]), cam.project([0.0, 6000.0, 0.0]));
        assert!(near.2 > far.2);
        let back = cam.point_at((near.0, near.1), near.2);
        assert!(dist(back, [8000.0, 0.0, 0.0]) < 1e-6, "{back:?}");
        // Behind the eye, nothing.
        let behind = add(cam.eye().unwrap(), mul(sub(cam.eye().unwrap(), cam.target), 0.5));
        assert!(cam.project(behind).0.is_nan());
        // Orbit, pan and zoom as a parallel view does: the target in the middle, the point under the cursor kept.
        let turned = cam.orbit(90.0, 10.0);
        let (x, y) = at(&turned, turned.target);
        assert!((x - 200.0).abs() < 1e-9 && (y - 150.0).abs() < 1e-9);
        assert!((turned.eye_distance().unwrap() - d).abs() < 1e-9, "orbiting keeps the eye as far off");
        let p = cam.unproject((100.0, 80.0));
        let (x, y) = at(&cam.pan((100.0, 80.0), (150.0, 120.0)), p);
        assert!((x - 150.0).abs() < 1e-6 && (y - 120.0).abs() < 1e-6);
        let zoomed = cam.zoom(2.0, (100.0, 80.0));
        let (x, y) = at(&zoomed, p);
        assert!((x - 100.0).abs() < 1e-6 && (y - 80.0).abs() < 1e-6);
        assert!((zoomed.eye_distance().unwrap() - d / 2.0).abs() < 1e-6, "zooming in walks the eye in");
        // A wider picture or a longer lens leaves the eye where it stood.
        for next in [cam.sized(800, 300, Some(LENS)), cam.sized(400, 300, Some(85.0))] {
            assert!(dist(next.eye().unwrap(), cam.eye().unwrap()) < 1e-6);
        }
        assert_eq!(cam.sized(400, 300, None).eye(), None, "back to parallel");
        assert_eq!(flat.sized(400, 300, Some(LENS)).scale, flat.scale, "into perspective, the target keeps its scale");
        // The eye raised to 1.6 m: the target stays, and the eye is that high, as far across the plan from it.
        let low = cam.with_eye_elevation(1600.0);
        let eye = low.eye().unwrap();
        assert!((eye[2] - 1600.0).abs() < 1e-6 && dist(low.target, cam.target) < 1e-9, "{eye:?}");
        let across = |c: &Camera| (c.eye().unwrap()[0] - c.target[0]).hypot(c.eye().unwrap()[1] - c.target[1]);
        assert!((across(&low) - across(&cam)).abs() < 1e-6);
        assert_eq!(low.eye_elevation(), Some(eye[2]));
        // A drag from a point's picture to another's moves it along an axis by as far as they are apart, however foreshortened.
        let (a, b) = ([8000.0, 0.0, 3000.0], [8000.0, 0.0, 500.0]);
        let moved = cam.along(2, a, at(&cam, a), at(&cam, b)).unwrap();
        assert!((moved + 2500.0).abs() < 1e-6, "{moved}");
        let moved = cam.along(1, a, at(&cam, a), at(&cam, [8000.0, 4000.0, 3000.0])).unwrap();
        assert!((moved - 4000.0).abs() < 1e-6, "{moved}");
    }

    #[test]
    fn a_3d_view_is_turned_to_perspective_through_a_lens_and_back_and_renders_so() {
        use serde_json::json;
        let mut s = house();
        let lens = |s: &Session| match s.model.default_3d().and_then(|v| s.model.elements.get(v)) {
            Some(Element::View3D(v)) => v.perspective.filter(|p| p.on).map(|p| p.lens),
            _ => None,
        };
        assert_eq!(lens(&s), None, "parallel to begin with");
        let r = s.execute("perspective", &json!({})).unwrap();
        assert_eq!((r["on"].as_bool(), r["lens"].as_f64()), (Some(true), Some(LENS)));
        assert_eq!(lens(&s), Some(LENS));
        s.execute("perspective", &json!({"lens": 50})).unwrap();
        assert_eq!(lens(&s), Some(50.0));
        // A lens no camera has, or a view that isn't 3D, is refused and changes nothing.
        for bad in [json!({"lens": 2}), json!({"lens": 5000}), json!({"lens": "long"}), json!({"on": "yes"}), json!({"view": "Level 1"})] {
            assert!(s.execute("perspective", &bad).is_err(), "{bad}");
        }
        assert_eq!(lens(&s), Some(50.0));
        // The 3D view renders as its camera sees it, and from as high as the eye is put.
        let png = |r: &serde_json::Value| r["pngBase64"].as_str().map(str::len);
        let seen = s.execute("render", &json!({"view": "{3D}", "width": 200, "height": 150})).unwrap();
        assert_eq!(seen["lens"].as_f64(), Some(50.0));
        let low = s.execute("render", &json!({"view": "{3D}", "width": 200, "height": 150, "eye_elevation": 1600})).unwrap();
        assert!((low["eye_elevation"].as_f64().unwrap() - 1600.0).abs() < 1e-6);
        assert_ne!(png(&seen), png(&low));
        // Turned off, it keeps its lens for when it's turned on again.
        let r = s.execute("perspective", &json!({"on": false})).unwrap();
        assert_eq!((r["on"].as_bool(), r["lens"].as_f64()), (Some(false), Some(50.0)));
        assert_eq!(lens(&s), None);
        let flat = s.execute("render", &json!({"view": "{3D}", "width": 200, "height": 150})).unwrap();
        assert!(flat["lens"].is_null() && flat["eye_elevation"].is_null());
        assert!(s.execute("render", &json!({"view": "{3D}", "eye_elevation": 1600})).is_err(), "a parallel view has no eye");
        s.execute("perspective", &json!({"on": true})).unwrap();
        assert_eq!(lens(&s), Some(50.0));
        // It is the view's, and saved with it.
        let reopened = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap().0;
        assert!(
            matches!(reopened.default_3d().and_then(|v| reopened.elements.get(v)), Some(Element::View3D(v)) if v.perspective.is_some())
        );
    }

    fn dist(a: P3, b: P3) -> f64 {
        dot(sub(a, b), sub(a, b)).sqrt()
    }

    /// The `camera` command: it creates a named perspective 3D view from an eye and a target, changes an
    /// existing one, and reads a camera back, as MCP and the desktop use it.
    #[test]
    fn a_camera_command_makes_and_reads_a_camera_view_from_an_eye_and_a_target() {
        use serde_json::json;
        let mut s = house();
        // The camera and the lit lens of the view named `name`, if it is a 3D view with one.
        let camera = |s: &Session, name: &str| -> Option<(crate::model::ViewCamera, Option<f64>)> {
            s.model.elements.iter().find_map(|(_, e)| match e {
                Element::View3D(v) if v.name == name => Some((v.camera?, v.perspective.filter(|p| p.on).map(|p| p.lens))),
                _ => None,
            })
        };
        // Creation: a new view stands where the eye looks at the target, in perspective, named by number.
        let eye = [-5000.0, -4000.0, 1600.0];
        let target = [4000.0, 3000.0, 1200.0];
        let r = s.execute("camera", &json!({"eye": eye, "target": target})).unwrap();
        let id = r["id"].as_u64().unwrap();
        assert_eq!(r["name"].as_str(), Some("Camera 1"));
        assert_eq!((r["eye"].clone(), r["target"].clone()), (json!(eye), json!(target)));
        assert_eq!((r["lens"].as_f64(), r["perspective"].as_bool()), (Some(LENS), Some(true)));
        assert_eq!(camera(&s, "Camera 1").map(|(_, l)| l), Some(Some(LENS)));
        assert!(matches!(s.model.elements.get(id), Some(Element::View3D(v)) if v.name == "Camera 1"));
        // A second camera is named after the first's.
        let r2 = s.execute("camera", &json!({"eye": [0.0, -8000.0, 1700.0], "target": [4000.0, 3000.0, 1000.0], "lens": 24})).unwrap();
        assert_eq!(r2["name"].as_str(), Some("Camera 2"));
        assert_eq!(r2["lens"].as_f64(), Some(24.0));
        // Changing a view's camera keeps its id and its number.
        let moved = s.execute("camera", &json!({"view": "Camera 1", "eye": [-6000.0, -5000.0, 2000.0], "target": target})).unwrap();
        assert_eq!(moved["view"].as_u64(), Some(id));
        assert_eq!(camera(&s, "Camera 1").map(|(c, _)| c.eye), Some([-6000.0, -5000.0, 2000.0]));
        // Its lens (its angle of view) changes on the same view, keeping its id and its points.
        let relensed =
            s.execute("camera", &json!({"view": "Camera 1", "eye": [-6000.0, -5000.0, 2000.0], "target": target, "lens": 50})).unwrap();
        assert_eq!((relensed["view"].as_u64(), relensed["lens"].as_f64()), (Some(id), Some(50.0)));
        assert_eq!(camera(&s, "Camera 1").map(|(c, l)| (c.eye, l)), Some(([-6000.0, -5000.0, 2000.0], Some(50.0))));
        // Reading the default `{3D}` before it was ever made: no camera, not in perspective, and reading made nothing.
        let before = s.execute("camera", &json!({"view": "{3D}"})).unwrap();
        assert_eq!(
            (before["eye"].clone(), before["target"].clone(), before["perspective"].clone()),
            (json!(null), json!(null), json!(false))
        );
        assert!(s.model.default_3d().is_none(), "reading made nothing");
        // A lens alone on a view with no camera yet has no points to keep: refused, and it makes nothing.
        assert!(s.execute("camera", &json!({"view": "{3D}", "lens": 50})).is_err());
        assert!(s.model.default_3d().is_none(), "a refused change made nothing");
        // The default 3D view can be given a camera too, by name.
        s.execute("camera", &json!({"view": "{3D}", "eye": [0.0, -12000.0, 9000.0], "target": [4000.0, 3000.0, 1500.0]})).unwrap();
        assert!(matches!(s.model.default_3d().and_then(|v| s.model.elements.get(v)), Some(Element::View3D(v)) if v.camera.is_some()));
        // Reading: the camera comes back with its lens; a view without one says so.
        let read = s.execute("camera", &json!({"view": "Camera 1"})).unwrap();
        assert_eq!((read["eye"].clone(), read["target"].clone()), (json!([-6000.0, -5000.0, 2000.0]), json!(target)));
        assert_eq!((read["lens"].as_f64(), read["perspective"].as_bool()), (Some(50.0), Some(true)));
        // A lens alone is a change, not a read: it keeps the eye and the target.
        let relensed_only = s.execute("camera", &json!({"view": "Camera 1", "lens": 80})).unwrap();
        assert_eq!(
            (relensed_only["eye"].clone(), relensed_only["target"].clone(), relensed_only["lens"].as_f64()),
            (json!([-6000.0, -5000.0, 2000.0]), json!(target), Some(80.0))
        );
        // A point alone moves just that point; the other stays where the camera had it.
        let eyed_only = s.execute("camera", &json!({"view": "Camera 1", "eye": [-7000.0, -4000.0, 2100.0]})).unwrap();
        assert_eq!(eyed_only["target"], json!(target));
        assert_eq!(camera(&s, "Camera 1").map(|(c, l)| (c.eye, l)), Some(([-7000.0, -4000.0, 2100.0], Some(80.0))));
        // Changed camera, still read back.
        let plain = s.execute("camera", &json!({"view": "Camera 2"})).unwrap();
        assert_eq!(plain["eye"], json!([0.0, -8000.0, 1700.0]));
        // The built camera's eye and target are the ones given (the render path uses them).
        let built = Camera::at(eye, target, LENS, 400, 300);
        assert!((built.eye().unwrap()[0] - eye[0]).abs() < 1e-6 && dist(built.eye().unwrap(), eye) < 1e-6, "{:?}", built.eye());
        assert_eq!(built.target, target);
        assert_eq!(built.lens, Some(LENS));
        // It is saved with the project and read back.
        let reopened = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap().0;
        let again = reopened.elements.iter().find(|(_, e)| matches!(e, Element::View3D(v) if v.name == "Camera 1"));
        assert!(again.is_some_and(|(_, e)| matches!(e, Element::View3D(v) if v.camera.is_some())), "the camera is saved");
    }

    /// What the `camera` command refuses: an eye at the target, bad coordinates, a lens no camera has, a view that
    /// isn't 3D, and a missing eye or target when one is asked for.
    #[test]
    fn the_camera_command_refuses_what_no_camera_would_be() {
        use serde_json::json;
        let mut s = house();
        let eye = [0.0, -8000.0, 1600.0];
        let target = [4000.0, 3000.0, 1200.0];
        for bad in [
            json!({"eye": eye, "target": eye}),
            json!({"eye": eye}),
            json!({"target": target}),
            json!({"eye": [f64::MAX, 0.0, 0.0], "target": target}),
            json!({"eye": "far", "target": target}),
            json!({"eye": [0.0, -8000.0], "target": target}),
            json!({"eye": eye, "target": target, "lens": 2}),
            json!({"eye": eye, "target": target, "lens": 5000}),
            json!({"view": "Level 1", "eye": eye, "target": target}),
            json!({"view": "nowhere", "eye": eye, "target": target}),
        ] {
            assert!(s.execute("camera", &bad).is_err(), "{bad}");
        }
        // A changed view stays as it was after a refused change.
        s.execute("camera", &json!({"eye": eye, "target": target})).unwrap();
        s.execute("camera", &json!({"view": "Camera 1", "eye": [1000.0, -9000.0, 1700.0], "target": target})).unwrap();
        assert!(s.execute("camera", &json!({"view": "Camera 1", "eye": eye, "target": eye})).is_err());
        assert!(
            matches!(
                s.model.elements.iter().find(|(_, e)| matches!(e, Element::View3D(v) if v.name == "Camera 1")),
                Some((_, Element::View3D(v))) if v.camera == Some(crate::model::ViewCamera { eye: [1000.0, -9000.0, 1700.0], target })
            ),
            "the refused change left the camera alone"
        );
    }

    /// A camera view renders from its own eye through its lens, and its picture differs from the default's.
    #[test]
    fn a_camera_view_renders_from_where_its_camera_stands() {
        use serde_json::json;
        let mut s = house();
        s.execute("camera", &json!({"eye": [-5000.0, -4000.0, 1600.0], "target": [4000.0, 3000.0, 1200.0]})).unwrap();
        let png = |r: &serde_json::Value| r["pngBase64"].as_str().map(str::len);
        let named = s.execute("render", &json!({"view": "Camera 1", "width": 300, "height": 200})).unwrap();
        assert_eq!(named["kind"].as_str(), Some("3D view"));
        assert_eq!(named["eye"], json!([-5000.0, -4000.0, 1600.0]));
        assert_eq!(named["lens"].as_f64(), Some(LENS));
        assert!(png(&named).is_some());
        // The default 3D view, fitted over the model, looks different.
        let flat = s.execute("render", &json!({"view": "{3D}", "width": 300, "height": 200})).unwrap();
        assert_ne!(png(&named), png(&flat));
        // Rendering the camera again is stable.
        let again = s.execute("render", &json!({"view": "Camera 1", "width": 300, "height": 200})).unwrap();
        assert_eq!(png(&named), png(&again));
        // A camera view renders through its lens, and asks for a usable picture.
        assert!(s.execute("render", &json!({"view": "Camera 1", "width": 5})).is_ok());
    }

    /// A camera stands on its level's plan: its mark is drawn there and picks as the view; another level's plan doesn't show it.
    #[test]
    fn a_camera_shows_on_its_levels_plan_and_a_pick_there_finds_it() {
        use serde_json::json;
        let mut s = house();
        let r = s.execute("camera", &json!({"eye": [12000.0, 3000.0, 1600.0], "target": [4000.0, 3000.0, 1200.0]})).unwrap();
        let id = r["id"].as_u64().unwrap();
        let d = crate::render::plan(&s.model, 100000, 900, 700);
        assert!(d.owners.iter().flatten().any(|o| *o == id), "its mark is on Level 1's plan");
        assert_eq!(d.pick(d.view.px(P2(12000.0, 3000.0)), 8.0), Some(id), "a pick at its eye finds the view");
        // Level 2's plan doesn't show it: the camera stands on Level 1.
        let up = crate::render::plan(&s.model, 100001, 900, 700);
        assert!(!up.owners.iter().flatten().any(|o| *o == id), "not on another level's plan");
        // Raised through Level 2's mark, it stands on Level 2's plan at once: the level follows the eye.
        s.execute("camera", &json!({"view": "Camera 1", "eye": [12000.0, 3000.0, 4000.0]})).unwrap();
        assert!(!crate::render::plan(&s.model, 100000, 900, 700).owners.iter().flatten().any(|o| *o == id), "gone from Level 1");
        assert!(
            crate::render::plan(&s.model, 100001, 900, 700).owners.iter().flatten().any(|o| *o == id),
            "its mark follows its eye to Level 2"
        );
    }

    /// Moving or mirroring a camera's mark on the plan takes the camera as a whole (each point keeping its height); a view
    /// with no camera of its own still has no place in plan.
    #[test]
    fn a_camera_view_moves_on_the_plan_as_a_whole() {
        use serde_json::json;
        let mut s = house();
        let r = s.execute("camera", &json!({"eye": [1500.0, -2200.0, 1600.0], "target": [5000.0, 3000.0, 1200.0]})).unwrap();
        let id = r["id"].as_u64().unwrap();
        let cam = |s: &Session| match s.model.elements.get(id) {
            Some(Element::View3D(v)) => v.camera,
            _ => None,
        };
        // Dragged east and north: both points go, each keeping its height.
        s.execute("move", &json!({"ids": [id], "by": [2000.0, 500.0]})).unwrap();
        assert_eq!(
            cam(&s),
            Some(crate::model::ViewCamera { eye: [3500.0, -1700.0, 1600.0], target: [7000.0, 3500.0, 1200.0] }),
            "the mark drags the camera with it"
        );
        assert_eq!(s.model.check(), Ok(()));
        // Mirrored over the east-west line: it looks back the other way, still at its heights.
        s.execute("mirror", &json!({"ids": [id], "axis": [[0.0, 0.0], [1000.0, 0.0]]})).unwrap();
        assert_eq!(
            cam(&s),
            Some(crate::model::ViewCamera { eye: [3500.0, 1700.0, 1600.0], target: [7000.0, -3500.0, 1200.0] }),
            "a mirror image flips it in plan, keeping its heights"
        );
        // The default `{3D}`, with no camera of its own, still has nothing to move.
        s.execute("perspective", &json!({})).unwrap();
        let flat = s.model.default_3d().unwrap_or_default();
        let e = s.execute("move", &json!({"ids": [flat], "by": [100.0, 0.0]})).unwrap_err();
        assert!(e.contains("has no place in plan"), "{e}");
    }

    #[test]
    fn a_perspective_picture_shows_and_picks_what_it_sees_and_cuts_away_what_is_behind_the_eye() {
        let s = house();
        let scene = Scene::new(&s.model);
        let cam = scene.fit_from(Camera { lens: Some(LENS), ..scene.fit(AZIMUTH, ELEVATION, 400, 300) }, &Look::default());
        let img = scene.render(&cam, &[]);
        // The wall along the south, at its middle, picks as a wall.
        let (x, y) = at(&cam, [4000.0, 0.0, 1500.0]);
        let wall = img.pick(x, y).and_then(|id| s.model.elements.get(id)).map(|e| e.category());
        assert_eq!(wall, Some("wall"));
        // The eye inside the house, at a person's height: the walls all round fill the picture, and the ones behind it
        // and those it stands across are drawn as far as they are in front of it.
        let inside = Camera { target: [4000.0, 3000.0, 1600.0], elevation: 0.0, scale: 400.0 * 20.0 / FILM / 1000.0, ..cam };
        assert!(inside.eye().is_some_and(|e| (0.0..8000.0).contains(&e[0]) && (0.0..6000.0).contains(&e[1])));
        let img = scene.render(&inside, &[]);
        let shown = (0..300).flat_map(|y| (0..400).map(move |x| (x, y))).filter(|&(x, y)| img.pick(f64::from(x), f64::from(y)).is_some());
        assert!(shown.count() > 400 * 300 / 2, "the walls are round the eye");
        // The floor runs on under the eye and behind it: what is in front of it is drawn at the picture's foot.
        let foot = img.pick(200.5, 299.5).and_then(|id| s.model.elements.get(id)).map(|e| e.category());
        assert_eq!(foot, Some("floor"));
    }

    #[test]
    fn the_picture_saves_as_png() {
        let s = house();
        let (_, img) = view(&s);
        let pm = tiny_skia::Pixmap::decode_png(&img.png().unwrap()).unwrap();
        assert_eq!((pm.width(), pm.height()), (400, 300));
    }

    /// The house drawn in `style`, from the default view, through the default 3D view's look.
    fn styled(s: &mut Session, style: &str) -> (Camera, Image) {
        s.execute("visual_style", &serde_json::json!({"style": style})).unwrap();
        let scene = Scene::new(&s.model);
        let cam = scene.fit(AZIMUTH, ELEVATION, 400, 300);
        let img = scene.render_in(&cam, &[], &Look::of_3d(&s.model));
        (cam, img)
    }

    /// The pixels of `img` that are lines or shading: not paper.
    fn inked(img: &Image) -> usize {
        img.rgba.chunks(4).filter(|c| c[..3] != [255, 255, 255]).count()
    }

    /// Whether a line passes within a pixel of `p`.
    fn near_a_line(cam: &Camera, img: &Image, p: P3) -> bool {
        let (x, y) = at(cam, p);
        (-1..=1).any(|dy| (-1..=1).any(|dx| img.color(x + f64::from(dx), y + f64::from(dy)) != PAPER))
    }

    /// The edges by the whole computation: a map from each side to the triangles on it.
    fn edges_by_a_map(scene: &Scene) -> Vec<(usize, [P3; 2])> {
        let corner = |t: &Tri, k: usize| t.p[k % 3];
        let q = |p: P3| p.map(|x| (x * 1e3).round() as i64);
        type Corner = [i64; 3];
        let mut on: HashMap<(Corner, Corner), Vec<(usize, usize)>> = HashMap::new();
        for (i, t) in scene.tris.iter().enumerate() {
            for k in 0..3 {
                let (qa, qb) = (q(corner(&t, k)), q(corner(&t, k + 1)));
                if qa != qb {
                    on.entry((qa.min(qb), qa.max(qb))).or_default().push((i, k));
                }
            }
        }
        let plane = |i: usize| scene.planes.get(i).copied();
        let mut edges: Vec<(usize, [P3; 2])> = on
            .into_values()
            .filter(|on| !matches!(on.as_slice(), [(x, _), (y, _)] if plane(*x) == plane(*y)))
            .map(|on| {
                (
                    on[0].0,
                    [
                        corner(&scene.tris.get(on[0].0).unwrap_or_default(), on[0].1),
                        corner(&scene.tris.get(on[0].0).unwrap_or_default(), on[0].1 + 1),
                    ],
                )
            })
            .collect();
        edges.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.partial_cmp(&y.1).unwrap()));
        edges
    }

    #[test]
    fn a_turned_curtain_patterns_parts_show_no_edge_across_their_faces() {
        let mut s = Session::new();
        let curtain = serde_json::json!({"columns": {"segments": [1000]}, "rows": {"segments": [1000]}, "angle": 30});
        s.execute("type", &serde_json::json!({"category": "wall", "name": "CW", "curtain": curtain})).unwrap();
        let made = s.execute("wall", &serde_json::json!({"points": [[0, 0], [3000, 0]], "type": "CW", "height": 3000})).unwrap();
        let id = made["ids"][0].as_u64().unwrap();
        let l = crate::curtain::layout(&s.model, s.model.wall(id).unwrap());
        // Each piece's edges: round its front, round its back, and along its sides, one for each corner of its face.
        let most: usize = l
            .parts
            .iter()
            .filter_map(|p| l.shapes[p.shape as usize].face.as_ref())
            .map(|f| 3 * geom::corners(&f.iter().map(|c| P2(c[0], c[1])).collect::<Vec<_>>()).len())
            .sum();
        assert!(most > 0);
        let scene = Scene::new(&s.model);
        let edges = scene.edges().iter().filter(|(i, _)| scene.tris.get(*i).is_some_and(|t| t.owner == id)).count();
        assert!(edges <= most, "{edges} edges, where its pieces have {most}: a face's triangles show");
    }

    #[test]
    fn the_edges_found_are_those_of_a_map_from_each_side_to_its_triangles() {
        let mut highrise = Session::new();
        highrise.execute("highrise", &serde_json::json!({})).unwrap();
        for (name, s) in [("house", house()), ("highrise", highrise)] {
            let scene = Scene::new(&s.model);
            let by_map = edges_by_a_map(&scene);
            assert!(by_map.len() > 100, "{name}: {} edges", by_map.len());
            assert_eq!(scene.edges(), by_map.as_slice(), "{name}");
        }
    }

    #[test]
    fn edges_asked_for_a_view_already_gone_are_not_kept_and_the_next_to_ask_finds_them() {
        let scene = Scene::new(&house().model);
        assert!(scene.edges_cancellable(&|| true).is_none());
        // Cancelled only after the sides are gathered: still nothing kept.
        let asked = std::cell::Cell::new(0);
        let later = || {
            asked.set(asked.get() + 1);
            asked.get() > 2
        };
        assert!(scene.edges_cancellable(&later).is_none());
        assert_eq!(scene.edges_cancellable(&|| false).unwrap(), edges_by_a_map(&scene).as_slice());
    }

    #[test]
    fn hidden_line_draws_faces_as_paper_with_their_edges_and_wireframe_every_edge_through_them() {
        let mut s = house();
        let (cam, shaded) = view(&s);
        let south = at(&cam, [5000.0, -100.0, 1500.0]);
        assert_ne!(shaded.color(south.0, south.1), PAPER, "shaded: a lit face");
        // Hidden line: paper faces, and their edges dark, as a section's picture has them.
        let (_, hidden) = styled(&mut s, "hidden_line");
        assert_eq!(hidden.color(south.0, south.1), PAPER);
        assert!(inked(&hidden) > 300 && inked(&hidden) < inked(&shaded) / 4, "{} of {}", inked(&hidden), inked(&shaded));
        let (x, y) = at(&cam, [5000.0, -100.0, 3000.0]);
        assert_ne!(hidden.color(x, y), PAPER, "the south wall's top edge");
        // The outer corner of the north west walls stands at the back, behind the walls: wireframe draws it through them.
        let hidden_edge = [-100.0, 6100.0, 1500.0];
        let (_, wire) = styled(&mut s, "wireframe");
        assert!(near_a_line(&cam, &wire, hidden_edge), "wireframe shows every edge");
        let through = wire.rgba.chunks(4).zip(hidden.rgba.chunks(4)).filter(|(w, h)| w[..3] != [255; 3] && h[..3] == [255; 3]).count();
        assert!(through > 50, "lines hidden line keeps hidden: {through}");
        // Faces stay paper; picking an edge finds its wall, a face nothing.
        assert_eq!(wire.color(south.0, south.1), PAPER);
        assert!(inked(&wire) > 300 && inked(&wire) < inked(&hidden) * 2, "{}", inked(&wire));
        assert_eq!(wire.pick(south.0, south.1), None, "a face isn't there to pick");
        assert_eq!(wire.pick(x, y), Some(100002), "the top edge of the south wall");
        // Back to shaded, the picture is as it was.
        let (_, again) = styled(&mut s, "shaded");
        assert_eq!(again.rgba, shaded.rgba);
    }

    #[test]
    fn wireframe_keeps_what_the_view_hides_hidden_and_takes_a_tint_and_an_edge_colour() {
        let mut s = house();
        let (cam, all) = styled(&mut s, "wireframe");
        s.script(r#"graphics {"view": "{3D}", "hide": ["door"]}"#).unwrap();
        let scene = Scene::new(&s.model);
        let look = Look::of_3d(&s.model);
        let plain = scene.render_in(&cam, &[], &look);
        assert!(inked(&plain) < inked(&all), "the door's edges are gone: {} of {}", inked(&plain), inked(&all));
        let tinted = scene.render_in(&cam, &[(100002, Rgb(255, 0, 0))], &look);
        let (x, y) = at(&cam, [5000.0, -100.0, 3000.0]);
        assert_eq!(tinted.color(x, y), Rgb(255, 0, 0), "a selected wall's edges in the selection's colour");
        let colours = plain.rgba.chunks(4).filter(|c| c[..3] != [255, 255, 255]).map(|c| (c[0], c[1], c[2])).collect::<BTreeSet<_>>();
        assert_eq!(colours, BTreeSet::from([(EDGE.0, EDGE.1, EDGE.2)]), "lines in the edge colour, nothing else");
    }

    #[test]
    fn a_section_cuts_a_tube_in_its_ring_an_oblique_one_in_an_ellipse_and_leaves_other_meshes_whole() {
        use crate::runs::Geom;
        // A pipe 200 across along east at 500 up, from x = 0 to 4000, and a section 2000 along it, level and then at 45°.
        let g = Geom { a: [0.0, 0.0, 500.0], b: [4000.0, 0.0, 500.0], width: 200.0, depth: 200.0, round: true };
        let (tris, caps) = g.tube();
        let tube =
            |cut| Solid::Mesh { owner: 1, color: EDGE, tex: 0, tris: tris.clone(), caps, round: true, shared: false, cut, vis: 0, part: 0 };
        let extent = |rings: &[Vec<P2>]| {
            let pts: Vec<P2> = rings.iter().flatten().copied().collect();
            let (lo, hi) = pts.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
                (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
            });
            (hi.0 - lo.0, hi.1 - lo.1, lo.0, lo.1)
        };
        let square = tube(true).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 2000.0);
        assert_eq!(square.len(), 1);
        let (w, h, x0, z0) = extent(&square);
        assert!(
            (w - 200.0).abs() < 1e-6 && (h - 200.0).abs() < 1e-6 && (x0 - 900.0).abs() < 1e-6 && (z0 - 400.0).abs() < 1e-6,
            "{w} {h} {x0} {z0}"
        );
        // A regular 24-gon in a circle of radius 100: its area, and counter-clockwise.
        let area = 12.0 * 100.0 * 100.0 * (std::f64::consts::TAU / 24.0).sin();
        assert!((geom::area(&square[0]) - area).abs() < 1e-6 * area, "{}", geom::area(&square[0]));
        // Slanting, its ring is longer along the line by 1 / sin 45°, as high as before.
        let slanted = tube(true).cuts(P2(1000.0, -1000.0), P2(1.0, 1.0).unit(), 3000.0);
        let (w, h, ..) = extent(&slanted);
        assert!((w - 200.0 * 2f64.sqrt()).abs() < 1e-6 && (h - 200.0).abs() < 1e-6, "{w} {h}");
        // Past the section's end it is clipped; clear of the pipe, or not allowed to be cut, it leaves nothing.
        let (w, ..) = extent(&tube(true).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 1050.0));
        assert!((w - 150.0).abs() < 1e-6, "{w}");
        // A line that starts inside the pipe cuts what is past its start only.
        let (w, _, x0, _) = extent(&tube(true).cuts(P2(2000.0, -50.0), P2(0.0, 1.0), 2000.0));
        assert!((w - 150.0).abs() < 1e-6 && x0.abs() < 1e-6, "{w} {x0}");
        assert!(tube(true).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 500.0).is_empty());
        assert!(tube(true).cuts(P2(5000.0, -1000.0), P2(0.0, 1.0), 2000.0).is_empty());
        assert!(tube(false).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 2000.0).is_empty());
        // A plane that lies in a face of a convex mesh (vertices exactly in it, no edge crossing it) gives that face.
        let corner = |x: f64, y: f64, z: f64| [x, y, z];
        let (a, b, c, d) = (corner(0.0, -100.0, 0.0), corner(200.0, -100.0, 0.0), corner(200.0, 100.0, 0.0), corner(0.0, 100.0, 0.0));
        let (e, f, g, h) =
            (corner(0.0, -100.0, 200.0), corner(200.0, -100.0, 200.0), corner(200.0, 100.0, 200.0), corner(0.0, 100.0, 200.0));
        let tris = vec![
            [a, c, b],
            [a, d, c],
            [e, f, g],
            [e, g, h],
            [a, b, f],
            [a, f, e],
            [b, c, g],
            [b, g, f],
            [c, d, h],
            [c, h, g],
            [d, a, e],
            [d, e, h],
        ];
        let cube = Solid::Mesh { owner: 1, color: EDGE, tex: 0, tris, caps: 0, round: false, shared: false, cut: true, vis: 0, part: 0 };
        let (w, h, ..) = extent(&cube.cuts(P2(0.0, 100.0), P2(1.0, 0.0), 1000.0));
        assert!((w - 200.0).abs() < 1e-6 && (h - 200.0).abs() < 1e-6, "{w} {h}");
        // A section along the pipe cuts it lengthwise: a strip as long as the pipe is and as high as it is round.
        let along = tube(true).cuts(P2(0.0, 0.0), P2(1.0, 0.0), 4000.0);
        let (w, h, ..) = extent(&along);
        assert!((w - 4000.0).abs() < 1e-6 && (h - 200.0).abs() < 1e-6, "{w} {h}");
    }

    #[test]
    fn a_lofted_mass_is_a_closed_skin_of_triangles_turned_out_that_encloses_its_exact_volume() {
        use serde_json::json;
        let mut s = crate::engine::Session::new();
        s.execute("level", &json!({"elevation": 6000, "name": "Level 3"})).unwrap();
        let (base, crown) =
            (json!([[0, 0], [10000, 0], [10000, 6000], [0, 6000]]), json!([[2000, 2000], [8000, 2000], [8000, 4000], [2000, 4000]]));
        let r = s.execute("mass", &json!({"boundary": base, "height": 6000, "top": crown})).unwrap();
        let id = r["id"].as_u64().unwrap_or_default();
        let mut tris = Vec::new();
        let solids = solids(&s.model);
        assert!(solids.iter().filter(|x| x.owner() == id).all(|x| matches!(x, Solid::Mesh { .. })));
        solids.iter().filter(|x| x.owner() == id).for_each(|x| x.tris(&mut tris));
        // Turned out, the sum of the tetrahedra to the origin is the volume: 6 m x (60 + 4 x 32 + 12) / 6 m².
        let volume: f64 = tris.iter().map(|t| dot(t.p[0], cross(t.p[1], t.p[2])) / 6.0).sum();
        assert!((volume - 200e9).abs() < 1.0, "{volume}");
        // Closed: each edge is walked once one way and once the other.
        let key = |p: P3| p.map(|x| (x * 1e3).round() as i64);
        let mut walked: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
        for t in &tris {
            for k in 0..3 {
                *walked.entry((key(t.p[k]), key(t.p[(k + 1) % 3]))).or_default() += 1;
            }
        }
        assert!(walked.iter().all(|((a, b), n)| *n == 1 && walked.get(&(*b, *a)) == Some(&1)), "an open or doubled edge");
        // Over its middle it stands 6 m; over a corner of its footprint, past the top outline, it is lower.
        assert_eq!(tops_at(&s.model, P2(5000.0, 3000.0)).get(&id), Some(&6000.0));
        let corner = tops_at(&s.model, P2(500.0, 500.0)).get(&id).copied().unwrap_or(f64::MAX);
        assert!(corner > 0.0 && corner < 6000.0, "{corner}");
        // A flat-sided loft is twelve triangles: two to each of four sides, and two to each cap.
        assert_eq!(tris.len(), 12);
    }

    #[test]
    fn a_twisted_loft_is_cut_into_strips_that_keep_its_volume_within_two_percent() {
        use serde_json::json;
        let mut s = crate::engine::Session::new();
        // 4 x 4 m at the base, turned 45° over 3 m: the exact volume is 3 m x (16 + 4 x 13.657 + 16) / 6 = 43.31 m³.
        let top = json!([[2000.0, -828.427], [4828.427, 2000.0], [2000.0, 4828.427], [-828.427, 2000.0]]);
        let r = s.execute("mass", &json!({"boundary": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "height": 3000, "top": top})).unwrap();
        let id = r["id"].as_u64().unwrap_or_default();
        let mut tris = Vec::new();
        solids(&s.model).iter().filter(|x| x.owner() == id).for_each(|x| x.tris(&mut tris));
        let volume: f64 = tris.iter().map(|t| dot(t.p[0], cross(t.p[1], t.p[2])) / 6.0).sum();
        let exact = r["volume_m3"].as_f64().unwrap_or_default() * 1e9;
        assert!((exact - 43.31e9).abs() < 0.01e9, "{exact}");
        assert!(volume < exact && volume > exact * 0.98, "{volume} of {exact}");
        assert!(tris.len() > 12 * 4, "its sides are strips: {}", tris.len());
    }

    /// The house's default 3D view with its Graphic Display Options set to `options`, 800 x 600, and its levels hidden so
    /// their lines draw over nothing; in perspective with `lens`.
    fn displayed(s: &mut Session, options: serde_json::Value, lens: Option<f64>) -> (Camera, Image) {
        s.execute("graphic_display_options", &options).unwrap();
        s.execute("graphics", &serde_json::json!({"view": "{3D}", "hide": ["levels"]})).unwrap();
        let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
        let cam = scene.fit_in(AZIMUTH, ELEVATION, 800, 600, &look);
        let cam = if lens.is_some() { scene.fit_from(Camera { lens, ..cam }, &look) } else { cam };
        (cam, scene.render_in(&cam, &[], &look))
    }

    /// How many of `img`'s pixels are drawn in the edge colour.
    fn edged(img: &Image) -> usize {
        img.rgba.chunks(4).filter(|c| c[..3] == [EDGE.0, EDGE.1, EDGE.2]).count()
    }

    #[test]
    fn ambient_shadows_darken_where_the_floor_meets_a_wall_and_leave_flat_faces_and_outer_edges_as_they_were() {
        for lens in [None, Some(LENS)] {
            let mut s = house();
            let (cam, plain) = displayed(&mut s, serde_json::json!({}), lens);
            let (_, shadowed) = displayed(&mut s, serde_json::json!({"ambient_shadows": true}), lens);
            let colour = |img: &Image, p: P3| {
                let (x, y) = at(&cam, p);
                img.color(x, y)
            };
            let darker = |p: P3| {
                let (a, b) = (colour(&plain, p), colour(&shadowed, p));
                [(a.0, b.0), (a.1, b.1), (a.2, b.2)].iter().map(|(a, b)| i32::from(*a) - i32::from(*b)).min().unwrap_or(0)
            };
            // Inside, the floor along the foot of the north wall (5) and the wall over it (seen over the south one), a few
            // pixels off the edge where they meet: in the corner they make.
            for (p, owner) in [([3000.0, 5840.0, 0.0], 100008), ([3000.0, 5900.0, 60.0], 100004)] {
                let (x, y) = at(&cam, p);
                assert_eq!(plain.pick(x, y), Some(owner), "{p:?}, {lens:?}");
                assert!(darker(p) >= 12, "{p:?}, {lens:?}: {}", darker(p));
            }
            // The middle of the floor, the south wall's outer face, and that face just under its top edge, which stands out.
            for p in [[2000.0, 4000.0, 0.0], [5000.0, -100.0, 1500.0], [5000.0, -100.0, 2950.0]] {
                assert_eq!(colour(&plain, p), colour(&shadowed, p), "{p:?}, {lens:?}");
            }
            // Turned off again, the picture is as it was.
            let (_, again) = displayed(&mut s, serde_json::json!({"ambient_shadows": false}), lens);
            assert_eq!(again.rgba, plain.rgba);
        }
    }

    #[test]
    fn edges_turned_off_leave_out_only_the_lines_and_a_silhouette_outlines_what_stands_against_what_is_behind_as_wide_as_set() {
        let mut s = house();
        let (cam, plain) = displayed(&mut s, serde_json::json!({}), None);
        assert!(edged(&plain) > 500, "{}", edged(&plain));
        let (_, bare) = displayed(&mut s, serde_json::json!({"edges": false}), None);
        assert_eq!(edged(&bare), 0, "no edges");
        // What changed was an edge, or one seen through the window's glass (100007), which is blended over it.
        let w = plain.width as usize;
        let changed: Vec<usize> =
            (0..plain.hit.len()).filter(|k| plain.rgba.get(4 * k..4 * k + 3) != bare.rgba.get(4 * k..4 * k + 3)).collect();
        let at_k = |k: usize| ((k % w) as f64, (k / w) as f64);
        let other: Vec<(Rgb, Option<Id>)> = changed
            .iter()
            .map(|&k| (plain.color(at_k(k).0, at_k(k).1), plain.pick(at_k(k).0, at_k(k).1)))
            .filter(|(c, id)| *c != EDGE && *id != Some(100007))
            .collect();
        assert!(
            changed.len() > 500 && other.is_empty(),
            "{} changed, of them not edges: {:?}",
            changed.len(),
            &other[..other.len().min(8)]
        );
        // Hidden Line draws its edges whatever the view says.
        s.execute("visual_style", &serde_json::json!({"style": "hidden_line"})).unwrap();
        let (_, hidden) = displayed(&mut s, serde_json::json!({}), None);
        assert!(edged(&hidden) > 500);
        s.execute("visual_style", &serde_json::json!({"style": "shaded"})).unwrap();
        // The south west corner, the house's left end, stands against nothing: across it, as many outline pixels as the width.
        let (x, y) = at(&cam, [-100.0, -100.0, 1500.0]);
        let across = |img: &Image| (-12..=12).filter(|dx| img.color(x + f64::from(*dx), y) == EDGE).count();
        let mut counts = Vec::new();
        for width in [1, 3, 6] {
            let (_, outlined) = displayed(&mut s, serde_json::json!({"silhouette": width}), None);
            assert_eq!(across(&outlined), width as usize, "{width} px");
            counts.push(edged(&outlined));
        }
        assert!(counts[0] > 300 && counts[1] > 2 * counts[0] && counts[2] > counts[1] + counts[0], "{counts:?}");
        // The south wall's face is no outline: the faces of one thing meet with no gap between them.
        let (fx, fy) = at(&cam, [5000.0, -100.0, 1500.0]);
        let (_, outlined) = displayed(&mut s, serde_json::json!({"silhouette": 6}), None);
        assert_ne!(outlined.color(fx, fy), EDGE);
        // The edges back on, and the silhouette drawn over them.
        let (_, both) = displayed(&mut s, serde_json::json!({"edges": true}), None);
        assert!(edged(&both) > edged(&outlined), "{} {}", edged(&both), edged(&outlined));
    }

    #[test]
    fn graphic_display_options_are_set_read_kept_in_the_file_undone_and_refused_when_wrong() {
        use serde_json::json;
        let mut s = house();
        let none = json!({"view": null, "edges": true, "silhouette": 0, "ambient_shadows": false});
        assert_eq!(s.execute("graphic_display_options", &json!({})).unwrap(), none);
        assert!(s.model.default_3d().is_none(), "reading makes no view");
        let r = s.execute("graphic_display_options", &json!({"silhouette": 3, "ambient_shadows": true})).unwrap();
        let v = s.model.default_3d().unwrap();
        assert_eq!(r, json!({"view": v, "edges": true, "silhouette": 3, "ambient_shadows": true}));
        // What is left out stays; by GD, as Revit's shortcut, and by the view's name.
        let r = s.execute("GD", &json!({"view": "{3D}", "edges": false})).unwrap();
        assert_eq!(r, json!({"view": v, "edges": false, "silhouette": 3, "ambient_shadows": true}));
        let shown = Look::of_3d(&s.model).display();
        assert_eq!(shown, DisplayOptions { edges: false, silhouette: 3, ambient_shadows: true });
        // Kept in the file, and read back.
        let (m, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!(Look::of_3d(&m).display(), shown);
        // Refused: what no outline is, what isn't on or off, a view that isn't 3D. Nothing changes.
        for p in [
            json!({"silhouette": 11}),
            json!({"silhouette": -1}),
            json!({"silhouette": 2.5}),
            json!({"silhouette": "wide"}),
            json!({"silhouette": 1e300}),
            json!({"edges": "no"}),
            json!({"ambient_shadows": 1}),
            json!({"view": "Level 1", "edges": true}),
        ] {
            assert!(s.execute("graphic_display_options", &p).is_err(), "{p}");
            assert_eq!(Look::of_3d(&s.model).display(), shown, "{p}");
        }
        // A file that says a wider one is refused as the model's check says.
        let mut file: serde_json::Value = serde_json::from_str(&s.model.to_json().unwrap()).unwrap();
        let text = file.to_string().replace("\"silhouette\":3", "\"silhouette\":40");
        assert_ne!(text, file.to_string());
        file = serde_json::from_str(&text).unwrap();
        let (wide, _) = Model::read(&file.to_string()).unwrap();
        assert!(wide.check().unwrap_err().contains("silhouette 40 px wide"));
        // Undone, a step at a time.
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(Look::of_3d(&s.model).display(), DisplayOptions { edges: true, silhouette: 3, ambient_shadows: true });
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(Look::of_3d(&s.model).display(), DisplayOptions::default());
    }

    /// A scene's triangles made on many threads are, to the bit, those one thread makes: the same triangles in the same order,
    /// planes numbered alike, the same faces, normals (shared alike), textures, copies and spans.
    #[test]
    fn a_scene_made_on_many_threads_is_the_one_made_on_one() {
        let mut tower = Session::new();
        tower.execute("tower", &serde_json::json!({"storeys": 2, "plate": "small"})).unwrap();
        // Walls of layers, painted, curved and of curtains: more than a thread's run of elements.
        let mut painted = brick_house();
        for i in 0..150 {
            let (x, y) = (f64::from(i % 15) * 3000.0, 10_000.0 + f64::from(i / 15) * 3000.0);
            let made = match i % 5 {
                0 => painted.execute("wall", &serde_json::json!({"points": [[x, y], [x + 2000.0, y + 1000.0]], "arc": 60})),
                1 => {
                    painted.execute("wall", &serde_json::json!({"points": [[x, y], [x + 2500.0, y]], "type": crate::curtain::CURTAIN_WALL}))
                }
                _ => painted.execute("wall", &serde_json::json!({"points": [[x, y], [x, y + 2500.0]], "type": "Brick wall"})),
            };
            let id = made.unwrap()["ids"][0].as_u64().unwrap();
            painted.execute("paint", &serde_json::json!({"ids": [id], "face": "exterior", "material": "Timber"})).unwrap();
        }
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        for (what, s) in [("tower", &tower), ("painted", &painted)] {
            let one = Scene::new_among_on(&s.model, None, &|| false, None).unwrap();
            let many = Scene::new_among_on(&s.model, None, &|| false, Some(&pool)).unwrap();
            assert!(one.tris.len() > 1000, "{what}: {} triangles", one.tris.len());
            assert!(one.tris == many.tris, "{what}: triangles");
            assert_eq!(one.planes, many.planes, "{what}: planes");
            assert!(one.faces == many.faces, "{what}: faces");
            assert!(one.smooth == many.smooth, "{what}: smooth normals");
            let shared = |x: &Scene| x.smooth.iter().flatten().map(|n| Arc::as_ptr(n) as usize).collect::<BTreeSet<_>>().len();
            assert_eq!(shared(&one), shared(&many), "{what}: normals held once");
            assert_eq!(one.spans, many.spans, "{what}: spans");
            assert_eq!(one.placements, many.placements, "{what}: copies");
            assert_eq!(one.shapes, many.shapes, "{what}: shapes");
            assert_eq!(one.shape_keys, many.shape_keys, "{what}: what each shape is");
            let skins = |x: &Scene| x.skins.iter().map(Option::is_some).collect::<Vec<_>>();
            assert_eq!(skins(&one), skins(&many), "{what}: textures");
            assert_eq!(one.table.next, many.table.next, "{what}: planes numbered");
            assert!(Scene::new_among_on(&s.model, None, &|| true, Some(&pool)).is_none(), "{what}: abandoned");
        }
    }
}
