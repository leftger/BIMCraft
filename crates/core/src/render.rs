//! Plan views: what a level's plan shows, as a display list of filled rings and polylines in
//! pixels, drawn to SVG or PNG. Drafting conventions: walls and columns the cut plane passes
//! through get a heavy outline and grey poché, and below it a thin one (faint past the view
//! range's bottom); doors a leaf and swing, windows glass lines, stairs their risers up to the cut
//! line and a walk line, roofs their ridge and hips (dashed overhead, below the view range's top),
//! rooms a tag, grids their type's line and a bubble at each end, dimensions witness lines and ticks
//! (an arc for an angle, an arrow for a radius), door and window tags their mark in a box, text
//! notes their lines, spot elevations a triangle and their height, sections their line and head,
//! elevations a marker, sloped floors their slope arrow, shafts their outline and a cross; all of
//! it inside the plan's crop region. A level's reflected ceiling plan cuts its walls higher, over
//! the doors, and looks up at its ceilings: their outlines and tiles. Sections and elevations draw the
//! same way along their line and up: the cut in poché, levels and grids, notes and spot
//! elevations, over the 3D view's hidden-line picture of what lies beyond.

use bimcraft_i18n::msg;

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt::Write;

use tiny_skia::{Color, FillRule, IntSize, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, StrokeDash, Transform};

use crate::geom::{self, P2};
use crate::graphics::{Detail, Look, scale_of};
use crate::model::Guid;
use crate::model::{
    Annotation, CEILING_CUT, Ceiling, DetailLine, DimKind, Dimension, Element, FilledRegion, Floor, Function, Grid, Id, Key, Layer,
    LeaderKind, Material, Model, Note, Opening, Pattern, PlanRange, Railing, Ramp, Roof, Section, Shaft, Stair, TOL, Tag, View3D, Wall,
};
use crate::pen::{Pen, Weights};
use crate::styles::{BY_CATEGORY, ObjectStyle};
use crate::texture::Sampler;
use crate::view_range::Zone;
use crate::view3d::{self, Camera, Clip, Image, Scene};
pub use crate::view3d::{FragmentStats, SectionCache};
use crate::walls::{self, Axis};
use crate::{font, massing, sheet, stairs, table};

mod again;
mod crop;
mod dimensions;
mod pick;
use dimensions::dimension;
mod regions;
mod section_again;
mod spots;

pub use again::PlanKept;
pub use spots::leader_end;

pub use crate::geom::Rgb;

pub const PAPER: Rgb = Rgb(255, 255, 255);
/// Wall poché, the grey of cut walls.
pub const POCHE: Rgb = Rgb(168, 168, 168);
/// A cut compound wall's layers that aren't its structure: lighter.
pub const LIGHT_POCHE: Rgb = Rgb(212, 212, 212);
pub(crate) const INK: Rgb = Rgb(25, 25, 25);
pub(crate) const FAINT: Rgb = Rgb(120, 120, 120);
/// How far apart a pattern's lines are in a [`Swatch`], px.
const SWATCH_GAP: f64 = 6.0;
/// A reference plane's line in plan.
pub(crate) const REFERENCE_PLANE: Rgb = Rgb(70, 140, 90);
/// A mass's outline, dashed.
const MASS: Rgb = Rgb(88, 112, 168);
/// Room for grid bubbles and the view title around the drawing, px.
const MARGIN: f64 = 70.0;

/// What a primitive draws of its element, for the view's overrides: lines and fills in projection
/// (what lies below the cut plane, beyond a section's line, annotation) or where the view cuts
/// it; lettering, which takes a line colour and no weight; and hatching, which takes neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Projection,
    Cut,
    Text,
    Pattern,
    /// Stroke-like pattern graphics: filled dots and font outlines take line colour overrides.
    LinePattern,
    /// What a placed image or PDF draws: its fills by the non-zero rule (a letter's counters and a frame's opening stay open),
    /// and kept in their own colours when it is selected or hovered, which a front end shows over the whole of it.
    Picture,
}

impl Part {
    /// Whether this part's lines turn their corners mitred, square as a cut wall's corner: all but lettering, whose strokes
    /// turn round, so a V's point doesn't stick out.
    pub(crate) fn mitred(self) -> bool {
        self != Part::Text
    }
}

impl Drawing {
    /// Whether primitive `i`'s corners are mitred ([`Part::mitred`]).
    pub(crate) fn mitred(&self, i: usize) -> bool {
        self.parts.get(i).is_none_or(|p| p.mitred())
    }
}

#[derive(Clone)]
pub enum Prim {
    /// Notes and title-block lettering: layout in paper mm, placement in pixels, and the exact paint it replaces.
    /// The fallback contains only fills and lines, already placed, in their original paint order.
    /// Cropping may leave only a subset of the layout; a text exporter must clip characters itself.
    /// After `Look::dress`, fallback fills take the override fill colour and lines take its color.
    Text {
        frame: NoteFrame,
        layout: std::sync::Arc<crate::text::Layout>,
        fallback: Vec<Prim>,
    },
    Fill {
        rings: Vec<Vec<(f32, f32)>>,
        color: Rgb,
    },
    Line {
        pts: Vec<(f32, f32)>,
        width: f32,
        color: Rgb,
        /// Its on and off lengths, px, again and again; none, solid.
        dash: Option<Vec<f32>>,
        closed: bool,
    },
    /// A picture, its top left corner `at`, a pixel to a pixel: a section's on a sheet. `ink` when all of it is one colour
    /// the view gives (a scan the view fills), not colours of its own: a dark canvas shows it as it is rather than dimmed.
    /// `angle` turns it about its own middle, radians on the drawing (y down; a positive angle looks clockwise).
    Image {
        at: (f32, f32),
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        ink: bool,
        angle: f32,
    },
}

impl Prim {
    /// Existing painters use these primitives, in order; lettering keeps its exact fallback paint.
    pub fn paint(&self) -> &[Prim] {
        match self {
            Prim::Text { fallback, .. } => fallback,
            _ => std::slice::from_ref(self),
        }
    }
    pub(crate) fn paint_mut(&mut self) -> &mut [Prim] {
        match self {
            Prim::Text { fallback, .. } => fallback,
            _ => std::slice::from_mut(self),
        }
    }

    fn restyled(&self, f: &impl Fn(&Prim) -> Prim) -> Prim {
        match self {
            Prim::Text { frame, layout, fallback } => {
                Prim::Text { frame: *frame, layout: layout.clone(), fallback: fallback.iter().map(f).collect() }
            }
            _ => f(self),
        }
    }

    /// Whether it is `o` to the bit: what it paints, where, in what. Lettering by its paint.
    pub fn same_as(&self, o: &Prim) -> bool {
        let pts = |x: &[(f32, f32)], y: &[(f32, f32)]| {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.0.to_bits() == q.0.to_bits() && p.1.to_bits() == q.1.to_bits())
        };
        let bits = |x: &Option<Vec<f32>>, y: &Option<Vec<f32>>| match (x, y) {
            (Some(x), Some(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| a.to_bits() == b.to_bits()),
            (None, None) => true,
            _ => false,
        };
        match (self, o) {
            (Prim::Text { frame: f, layout: l, fallback: x }, Prim::Text { frame: g, layout: m, fallback: y }) => {
                f == g && (std::sync::Arc::ptr_eq(l, m) || l == m) && x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.same_as(q))
            }
            (Prim::Fill { rings: r, color: c }, Prim::Fill { rings: s, color: e }) => {
                c == e && r.len() == s.len() && r.iter().zip(s).all(|(x, y)| pts(x, y))
            }
            (
                Prim::Line { pts: p, width: w, color: c, dash: x, closed: k },
                Prim::Line { pts: q, width: v, color: e, dash: y, closed: l },
            ) => pts(p, q) && w.to_bits() == v.to_bits() && c == e && k == l && bits(x, y),
            (
                Prim::Image { at: p, width: w, height: h, rgba: r, ink: i, angle: a },
                Prim::Image { at: q, width: v, height: g, rgba: s, ink: j, angle: b },
            ) => pts(&[*p], &[*q]) && w == v && h == g && i == j && a.to_bits() == b.to_bits() && r == s,
            _ => false,
        }
    }

    /// What it paints, hashed into `h`: the same for primitives [`Prim::same_as`] each other, by their paint (lettering's
    /// fallback, a picture's size and place).
    pub fn hash_paint(&self, h: &mut impl std::hash::Hasher) {
        for p in self.paint() {
            match p {
                Prim::Fill { rings, color } => {
                    h.write_u8(1);
                    h.write_u32(u32::from(color.0) << 16 | u32::from(color.1) << 8 | u32::from(color.2));
                    for r in rings {
                        h.write_usize(r.len());
                        r.iter().for_each(|q| h.write_u64(u64::from(q.0.to_bits()) << 32 | u64::from(q.1.to_bits())));
                    }
                }
                Prim::Line { pts, width, color, dash, closed } => {
                    h.write_u8(2);
                    h.write_u32(width.to_bits());
                    h.write_u32(u32::from(color.0) << 16 | u32::from(color.1) << 8 | u32::from(color.2));
                    h.write_u8(u8::from(*closed));
                    dash.iter().flatten().for_each(|v| h.write_u32(v.to_bits()));
                    h.write_usize(pts.len());
                    pts.iter().for_each(|q| h.write_u64(u64::from(q.0.to_bits()) << 32 | u64::from(q.1.to_bits())));
                }
                Prim::Image { at, width, height, .. } => {
                    h.write_u8(3);
                    h.write_u64(u64::from(at.0.to_bits()) << 32 | u64::from(at.1.to_bits()));
                    h.write_u32(*width);
                    h.write_u32(*height);
                }
                Prim::Text { .. } => h.write_u8(4),
            }
        }
    }

    /// Its points, px: a fill's rings', a line's, a picture's corners.
    pub fn points(&self) -> Vec<(f32, f32)> {
        match self {
            Prim::Text { fallback, .. } => fallback.iter().flat_map(Prim::points).collect(),
            Prim::Fill { rings, .. } => rings.iter().flatten().copied().collect(),
            Prim::Line { pts, .. } => pts.clone(),
            Prim::Image { at, width, height, angle, .. } => Prim::image_corners(*at, *width, *height, *angle),
        }
    }

    /// The same, `dx` px right and `dy` down.
    pub(crate) fn moved(self, dx: f32, dy: f32) -> Prim {
        let mv = |pts: Vec<(f32, f32)>| pts.into_iter().map(|(x, y)| (x + dx, y + dy)).collect();
        match self {
            Prim::Text { mut frame, layout, fallback } => {
                frame.at = (frame.at.0 + dx, frame.at.1 + dy);
                Prim::Text { frame, layout, fallback: fallback.into_iter().map(|p| p.moved(dx, dy)).collect() }
            }
            Prim::Fill { rings, color } => Prim::Fill { rings: rings.into_iter().map(mv).collect(), color },
            Prim::Line { pts, width, color, dash, closed } => Prim::Line { pts: mv(pts), width, color, dash, closed },
            Prim::Image { at, width, height, rgba, ink, angle } => {
                Prim::Image { at: (at.0 + dx, at.1 + dy), width, height, rgba, ink, angle }
            }
        }
    }

    /// The same, turned `angle` radians about `about`, in the drawing's pixels (y down; a positive angle looks
    /// clockwise). Lettering carries its frame's angle and turns its fallback paint; a picture carries its own angle,
    /// so a painter turns it exactly, without resampling its pixels.
    pub(crate) fn rotated(self, about: (f32, f32), angle: f32) -> Prim {
        let (sin, cos) = snap_sin_cos(angle.sin_cos());
        let at = |(x, y): (f32, f32)| {
            let (dx, dy) = (x - about.0, y - about.1);
            (about.0 + dx * cos - dy * sin, about.1 + dx * sin + dy * cos)
        };
        let pts = |pts: Vec<(f32, f32)>| pts.into_iter().map(&at).collect();
        match self {
            Prim::Text { mut frame, layout, fallback } => {
                frame.at = at(frame.at);
                frame.angle += angle;
                Prim::Text { frame, layout, fallback: fallback.into_iter().map(|p| p.rotated(about, angle)).collect() }
            }
            Prim::Fill { rings, color } => {
                Prim::Fill { rings: rings.into_iter().map(|r| r.into_iter().map(&at).collect()).collect(), color }
            }
            Prim::Line { pts: line, width, color, dash, closed } => Prim::Line { pts: pts(line), width, color, dash, closed },
            Prim::Image { at: corner, width, height, rgba, ink, angle: turn } => {
                let (w, h) = (width as f32 / 2.0, height as f32 / 2.0);
                let middle = at((corner.0 + w, corner.1 + h));
                Prim::Image { at: (middle.0 - w, middle.1 - h), width, height, rgba, ink, angle: turn + angle }
            }
        }
    }

    /// An image's corners, clockwise from its top left, turned about its middle by `angle`.
    fn image_corners(at: (f32, f32), width: u32, height: u32, angle: f32) -> Vec<(f32, f32)> {
        let plain = Prim::corners(at, width, height);
        if !(angle.is_finite() && angle != 0.0) {
            return plain;
        }
        let middle = (at.0 + width as f32 / 2.0, at.1 + height as f32 / 2.0);
        let (sin, cos) = snap_sin_cos(angle.sin_cos());
        plain
            .into_iter()
            .map(|(x, y)| {
                let (dx, dy) = (x - middle.0, y - middle.1);
                (middle.0 + dx * cos - dy * sin, middle.1 + dx * sin + dy * cos)
            })
            .collect()
    }

    /// An image's corners, clockwise from its top left.
    fn corners(at: (f32, f32), width: u32, height: u32) -> Vec<(f32, f32)> {
        let (w, h) = (width as f32, height as f32);
        vec![at, (at.0 + w, at.1), (at.0 + w, at.1 + h), (at.0, at.1 + h)]
    }

    /// What of it lies inside the box from pixel `lo` to `hi`: a fill's rings clipped, a line in
    /// the pieces inside, a picture's whole pixels inside.
    pub(crate) fn cropped(self, lo: (f32, f32), hi: (f32, f32)) -> Vec<Prim> {
        let mm = |p: (f32, f32)| P2(f64::from(p.0), f64::from(p.1));
        let px = |p: P2| (p.0 as f32, p.1 as f32);
        match self {
            Prim::Text { frame, layout, fallback } => {
                let fallback: Vec<_> = fallback.into_iter().flat_map(|p| p.cropped(lo, hi)).collect();
                if fallback.is_empty() { Vec::new() } else { vec![Prim::Text { frame, layout, fallback }] }
            }
            Prim::Fill { rings, color } => {
                let rings: Vec<Vec<(f32, f32)>> = rings.iter().map(|r| clip_ring(r, lo, hi)).filter(|r| r.len() >= 3).collect();
                if rings.is_empty() { Vec::new() } else { vec![Prim::Fill { rings, color }] }
            }
            Prim::Line { pts, width, color, dash, closed } => {
                let inside = |p: &(f32, f32)| (lo.0..=hi.0).contains(&p.0) && (lo.1..=hi.1).contains(&p.1);
                if pts.iter().all(inside) {
                    return vec![Prim::Line { pts, width, color, dash, closed }];
                }
                let close = closed.then(|| pts.last().copied().zip(pts.first().copied())).flatten();
                let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
                for (a, b) in pts.iter().copied().zip(pts.iter().copied().skip(1)).chain(close) {
                    let Some((p, q)) = clip(mm(a), mm(b), mm(lo), mm(hi)) else { continue };
                    let (p, q) = (px(p), px(q));
                    match runs.last_mut() {
                        Some(run) if run.last() == Some(&p) => run.push(q),
                        _ => runs.push(vec![p, q]),
                    }
                }
                runs.into_iter().map(|pts| Prim::Line { pts, width, color, dash: dash.clone(), closed: false }).collect()
            }
            Prim::Image { at, width, height, rgba, ink, angle } => {
                let side = |lo: f32, hi: f32, from: f32, n: u32| {
                    let first = (lo - from).ceil().clamp(0.0, n as f32) as u32;
                    (first, ((hi - from).floor().clamp(0.0, n as f32) as u32).max(first))
                };
                let ((x0, x1), (y0, y1)) = (side(lo.0, hi.0, at.0, width), side(lo.1, hi.1, at.1, height));
                if x1 == x0 || y1 == y0 {
                    return Vec::new();
                }
                let row = (x1 - x0) as usize * 4;
                let mut kept = Vec::with_capacity(row * (y1 - y0) as usize);
                for y in y0..y1 {
                    let from = (y as usize * width as usize + x0 as usize) * 4;
                    kept.extend_from_slice(rgba.get(from..from + row).unwrap_or_default());
                }
                vec![Prim::Image { at: (at.0 + x0 as f32, at.1 + y0 as f32), width: x1 - x0, height: y1 - y0, rgba: kept, ink, angle }]
            }
        }
    }
}

/// Model millimetres (y up) to image pixels (y down). In a section or elevation, the first
/// coordinate runs along its line from its start, the second up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Pixels per millimetre.
    pub scale: f64,
    pub cx: f64,
    pub cy: f64,
    pub width: u32,
    pub height: u32,
    /// How far the model is turned on screen about the view's middle, degrees counter-clockwise: a plan oriented to true
    /// north turns it by the angle to true north ([`view_angle`]); 0, project north up.
    pub angle: f64,
}

impl View {
    /// The turn's sine and cosine; none for a view not turned, which takes the plain path.
    fn turn(&self) -> Option<(f64, f64)> {
        (self.angle != 0.0 && self.angle.is_finite()).then(|| self.angle.to_radians().sin_cos())
    }

    pub fn px(&self, p: P2) -> (f32, f32) {
        let (mut dx, mut dy) = (p.0 - self.cx, p.1 - self.cy);
        if let Some((sin, cos)) = self.turn() {
            (dx, dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        }
        ((f64::from(self.width) / 2.0 + dx * self.scale) as f32, (f64::from(self.height) / 2.0 - dy * self.scale) as f32)
    }

    /// The model point at a pixel: the inverse of [`View::px`].
    pub fn mm(&self, (x, y): (f32, f32)) -> P2 {
        let (mut dx, mut dy) =
            ((f64::from(x) - f64::from(self.width) / 2.0) / self.scale, -(f64::from(y) - f64::from(self.height) / 2.0) / self.scale);
        if let Some((sin, cos)) = self.turn() {
            (dx, dy) = (dx * cos + dy * sin, -dx * sin + dy * cos);
        }
        P2(self.cx + dx, self.cy + dy)
    }

    /// A model direction (a vector, mm) as it runs on screen, px: x right, y down.
    pub fn along(&self, v: P2) -> (f64, f64) {
        let (mut dx, mut dy) = (v.0, v.1);
        if let Some((sin, cos)) = self.turn() {
            (dx, dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        }
        (dx * self.scale, -dy * self.scale)
    }

    /// The model box the view shows: its four corners' bounds, the whole of it however it is turned.
    pub fn shown(&self) -> [P2; 2] {
        let (w, h) = (self.width as f32, self.height as f32);
        let corners = [self.mm((0.0, 0.0)), self.mm((w, 0.0)), self.mm((0.0, h)), self.mm((w, h))];
        let lo = corners.iter().fold(P2(f64::MAX, f64::MAX), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
        let hi = corners.iter().fold(P2(f64::MIN, f64::MIN), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
        [lo, hi]
    }
}

pub struct Drawing {
    pub view: View,
    pub prims: Vec<Prim>,
    /// The element each primitive draws, for picking and highlighting.
    pub owners: Vec<Option<Id>>,
    /// What each primitive draws of its element, for overrides.
    pub parts: Vec<Part>,
    /// The pen each stroke or pattern dot is drawn in, for [`Drawing::weigh`] to size; none for other fills, pictures, lettering and
    /// what is sized already (a view's lines on a sheet).
    pub pens: Vec<Option<Pen>>,
    /// The subcategory each primitive is drawn in (`dooropening`), for its object style and the view's overrides of it; none,
    /// its owner's category. It may be shorter than `prims`, which a primitive pushed past it isn't in.
    pub(crate) subs: Vec<Option<&'static str>>,
    regions: regions::Layers,
    /// What it could not draw as asked, in English (a fill pattern too dense, or unsupported lettering): for a front end to say.
    pub notes: Vec<String>,
    /// What the pens draw in this view, mm on paper: the project's line weights at its scale.
    pub(crate) weights: Weights,
    /// The element being drawn now, and the part of it.
    owner: Option<Id>,
    pub(crate) part: Part,
    sub: Option<&'static str>,
    /// How big annotation is drawn, times the pixels it is drawn in: see [`annotation`].
    pub(crate) k: f32,
    /// How many times [`sheet::DENSITY`] pixels a mm of the paper the view stands for is, so the pens' size: `k`, not
    /// clamped ([`paper_of`]).
    paper: f32,
    /// How much of what the view cuts it draws.
    detail: Detail,
    pattern_styles: std::collections::BTreeMap<Id, [crate::graphics::Style; 2]>,
    /// What a pick takes before anything under it: Site's points, which stand on walls' corners and the like.
    pub(crate) on_top: Vec<Id>,
    /// The pixels its image fills cover so far, held to [`MAX_IMAGE_FILL`].
    pictured: usize,
    /// Where its primitives are, for picking: made when it is first picked from, once it is finished.
    grid: std::sync::OnceLock<pick::Grid>,
    /// The pass of a plan's draw each primitive was drawn in, and the element that pass was drawing then, for a plan drawn again
    /// after an edit to put what it draws again in their places (`again.rs`). As long as `prims` once [`Drawing::mark`]ed; a pass
    /// over no one element has none.
    pub(crate) stages: Vec<u16>,
    pub(crate) drawers: Vec<Option<Id>>,
    stage: u16,
    drawer: Option<Id>,
}

impl Drawing {
    /// Paint primitives in drawing order, paired with their top-level index for ownership and style.
    pub fn paint_prims(&self) -> impl DoubleEndedIterator<Item = (usize, &Prim)> {
        self.prims.iter().enumerate().flat_map(|(i, p)| p.paint().iter().map(move |p| (i, p)))
    }

    /// A copy through the same view, each primitive as `f` makes it, its owners, parts and pens kept: how it prints in other
    /// colours or other lines. For lettering, `f` sees its fallback paint; placement and layout are kept.
    pub fn restyled(&self, f: impl Fn(&Prim) -> Prim) -> Drawing {
        let mut d = Drawing::new(self.view);
        d.prims = self.prims.iter().map(|p| p.restyled(&f)).collect();
        d.owners = self.owners.clone();
        d.parts = self.parts.clone();
        d.pens = self.pens.clone();
        d.notes = self.notes.clone();
        d
    }

    /// Turns every primitive from `start` on about `about` (drawing px) by `paper_angle` degrees counter-clockwise on
    /// the paper. The drawing's y is down, so the screen angle is its negative. Owners, parts, pens and subcategories
    /// stay aligned with the primitives; 0° touches nothing.
    pub(crate) fn rotate_from(&mut self, start: usize, about: (f32, f32), paper_angle: f64) {
        if !paper_angle.is_finite() || paper_angle == 0.0 || start >= self.prims.len() {
            return;
        }
        let (sin, cos) = sin_cos_degrees(-paper_angle);
        let angle = sin.atan2(cos);
        // Replaced one by one, never cloned: a picture's pixels are large.
        let dummy = Prim::Line { pts: Vec::new(), width: 0.0, color: Rgb(0, 0, 0), dash: None, closed: false };
        for p in &mut self.prims[start..] {
            let taken = std::mem::replace(p, dummy.clone());
            *p = taken.rotated(about, angle);
        }
    }

    /// Nothing yet, through `view`.
    pub fn new(view: View) -> Drawing {
        Drawing {
            view,
            prims: Vec::new(),
            owners: Vec::new(),
            parts: Vec::new(),
            pens: Vec::new(),
            subs: Vec::new(),
            regions: regions::Layers::default(),
            notes: Vec::new(),
            weights: Weights::default(),
            owner: None,
            part: Part::Projection,
            sub: None,
            k: 1.0,
            paper: 1.0,
            detail: Detail::Fine,
            pattern_styles: std::collections::BTreeMap::new(),
            on_top: Vec::new(),
            pictured: 0,
            grid: std::sync::OnceLock::new(),
            stages: Vec::new(),
            drawers: Vec::new(),
            stage: 0,
            drawer: None,
        }
    }

    /// A copy of a plan's draw before it is finished, to finish: its primitives and what each is of, its pens, and the model layer
    /// its regions are over.
    pub(crate) fn copy(&self) -> Drawing {
        use rayon::prelude::*;
        let mut d = Drawing::new(self.view);
        // Each primitive cloned on its own, on every core: a storey's plan holds seventy thousand.
        d.prims = self.prims.par_iter().with_min_len(4096).cloned().collect();
        d.owners = self.owners.clone();
        d.parts = self.parts.clone();
        d.pens = self.pens.clone();
        d.subs = self.subs.clone();
        d.notes = self.notes.clone();
        (d.weights, d.part, d.k, d.paper, d.detail) = (self.weights, self.part, self.k, self.paper, self.detail);
        d.pattern_styles = self.pattern_styles.clone();
        d.on_top = self.on_top.clone();
        d.pictured = self.pictured;
        if self.regions.on() {
            d.regions = regions::Layers::new(self.regions.end(), None);
        }
        d
    }

    /// The primitives pushed since the last mark given the pass and element being drawn now.
    pub(crate) fn mark(&mut self) {
        let n = self.prims.len();
        self.stages.resize(n, self.stage);
        self.drawers.resize(n, self.drawer);
    }

    /// What is pushed next is of plan pass `stage`, of no one element until [`Drawing::drawing`] says.
    pub(crate) fn stage(&mut self, stage: u16) {
        self.mark();
        self.stage = stage;
        self.drawer = None;
    }

    /// What is pushed next is drawn for element `id`, whatever owns it.
    pub(crate) fn drawing(&mut self, id: Option<Id>) {
        if self.drawer != id {
            self.mark();
            self.drawer = id;
        }
    }
    /// Finish the model layer before view-specific regions and annotation are drawn.
    pub(crate) fn model_under_regions(&mut self, section: Option<Id>) {
        self.linked_under();
        self.regions = regions::Layers::new(self.prims.len(), section);
    }
    /// The picture the section drawn under the regions is over, which they keep the ink of: given by whoever has it, else drawn
    /// when a region first wants it.
    pub(crate) fn picture(&mut self, m: &Model, section: Id, image: &Image) {
        if regions::wanted(m, section) {
            self.regions.picture(image, self.view);
        }
    }

    /// What the primitives pushed next draw.
    pub(crate) fn own(&mut self, owner: Option<Id>) {
        self.owner = owner;
    }
    /// The part of their element the primitives pushed next draw.
    pub(crate) fn part(&mut self, part: Part) {
        self.part = part;
    }
    pub(crate) fn push(&mut self, p: Prim) {
        self.push_pen(p, None);
    }
    /// The subcategory the primitives pushed next are drawn in.
    pub(crate) fn sub(&mut self, sub: Option<&'static str>) {
        self.sub = sub;
    }
    /// The subcategory of each primitive, as long as `prims`.
    fn take_subs(&mut self) -> Vec<Option<&'static str>> {
        let mut subs = std::mem::take(&mut self.subs);
        subs.resize(self.prims.len(), None);
        subs
    }
    fn push_pen(&mut self, p: Prim, pen: Option<Pen>) {
        self.subs.resize(self.prims.len(), None);
        self.subs.push(self.sub);
        self.prims.push(p);
        self.owners.push(self.owner);
        self.parts.push(self.part);
        self.pens.push(pen);
    }
    /// A line through pixels `pts` in `pen`, `dash`ed if it says.
    pub(crate) fn stroke(&mut self, pts: Vec<(f32, f32)>, pen: Pen, color: Rgb, dash: Option<Vec<f32>>, closed: bool) {
        let width = self.width(pen);
        self.push_pen(Prim::Line { pts, width, color, dash, closed }, Some(pen));
    }
    /// One shared path for detail lines and region boundaries, in paper units.
    fn styled(&mut self, m: &Model, st: &crate::lines::LineStyle, mut pts: Vec<(f32, f32)>, closed: bool) {
        let k = sheet::DENSITY as f32 * self.paper;
        let pattern = st.pattern.as_ref().and_then(|n| m.line_patterns.get(n));
        let color = Rgb(st.color[0], st.color[1], st.color[2]);
        if let Some(p) = pattern.filter(|p| !p.is_dash()) {
            if closed && let Some(first) = pts.first().copied() {
                pts.push(first);
            }
            let part = std::mem::replace(&mut self.part, Part::LinePattern);
            for graphic in p.geometry(&pts, k, (self.weights.mm(st.pen, true) * sheet::DENSITY) as f32 * self.paper, color) {
                self.push_pen(graphic.prim, graphic.weighted.then_some(st.pen));
            }
            self.part = part;
        } else {
            self.stroke(pts, st.pen, color, pattern.and_then(|p| p.dash(k)), closed);
        }
    }

    /// Each line's width as its pen draws it in this view, as annotation where `annotation` says its owner is, else as
    /// the model: the last step of drawing a view, once its overrides have set their pens.
    pub(crate) fn weigh(&mut self, annotation: impl Fn(Option<Id>) -> bool) {
        let (weights, k) = (self.weights, self.paper);
        for ((prim, owner), pen) in self.prims.iter_mut().zip(&self.owners).zip(&self.pens) {
            let Some(pen) = pen else { continue };
            let width = (weights.mm(*pen, annotation(*owner)) * sheet::DENSITY) as f32 * k;
            match prim {
                Prim::Line { width: w, .. } => *w = width,
                // Only dot fills carry a pen. Other fills and font outlines keep their geometry.
                Prim::Fill { rings, .. } => {
                    let bounds = rings.iter().flatten().fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(lo, hi), &(x, y)| {
                        ((lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y)))
                    });
                    let ((l, t), (r, b)) = bounds;
                    let diameter = r - l;
                    if diameter > 0.0 && diameter.is_finite() {
                        let k = if width > 0.0 { width } else { 1.0 } / diameter;
                        let (cx, cy) = ((l + r) * 0.5, (t + b) * 0.5);
                        for (x, y) in rings.iter_mut().flatten() {
                            *x = cx + (*x - cx) * k;
                            *y = cy + (*y - cy) * k;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    /// What a link builds, first, so what the project draws lies over it: each kept in the order it was drawn in.
    pub(crate) fn linked_under(&mut self) {
        let under = |o: &Option<Id>| o.is_some_and(crate::link::is_linked);
        if !self.owners.iter().any(under) {
            return;
        }
        let subs = self.take_subs();
        self.mark();
        let prims = std::mem::take(&mut self.prims);
        type Kept = (Prim, Option<Id>, Part, Option<Pen>, Option<&'static str>, u16, Option<Id>);
        let mut all: Vec<Kept> = prims
            .into_iter()
            .zip(std::mem::take(&mut self.owners))
            .zip(std::mem::take(&mut self.parts))
            .zip(std::mem::take(&mut self.pens))
            .zip(subs)
            .zip(std::mem::take(&mut self.stages).into_iter().zip(std::mem::take(&mut self.drawers)))
            .map(|(((((p, o), part), pen), sub), (stage, drawer))| (p, o, part, pen, sub, stage, drawer))
            .collect();
        all.sort_by_key(|(_, o, ..)| !under(o));
        for (p, o, part, pen, sub, stage, drawer) in all {
            self.prims.push(p);
            self.owners.push(o);
            self.parts.push(part);
            self.pens.push(pen);
            self.subs.push(sub);
            self.stages.push(stage);
            self.drawers.push(drawer);
        }
    }
    /// Every line and fill of the elements in `ids` lightened toward the paper as `fade` says: a plan's underlay.
    fn fade_owned(&mut self, ids: &std::collections::BTreeSet<Id>, fade: crate::graphics::Fade) {
        if ids.is_empty() {
            return;
        }
        for (prim, owner) in self.prims.iter_mut().zip(&self.owners) {
            if !owner.is_some_and(|o| ids.contains(&o)) {
                continue;
            }
            for p in prim.paint_mut() {
                match p {
                    Prim::Line { color, .. } | Prim::Fill { color, .. } => *color = fade.apply(*color),
                    Prim::Image { .. } | Prim::Text { .. } => {}
                }
            }
        }
    }

    /// The solid fills of a surface pushed since `from` (a floor's pattern or its background, filled), first, in the order they
    /// were drawn in: under all else pushed since, so a room's colour lies over them and under their lines.
    fn solid_fills_under(&mut self, from: usize, stage: u16) {
        fn put<T>(v: &mut Vec<T>, from: usize, order: &[usize]) {
            let mut tail: Vec<Option<T>> = v.drain(from.min(v.len())..).map(Some).collect();
            v.extend(order.iter().filter_map(|&i| tail.get_mut(i.checked_sub(from)?).and_then(Option::take)));
        }
        let solid = |i: &usize| {
            self.parts.get(*i) == Some(&Part::Pattern)
                && matches!(self.pens.get(*i), Some(None))
                && matches!(self.prims.get(*i), Some(Prim::Fill { .. }))
        };
        let mut order: Vec<usize> = (from..self.prims.len()).collect();
        if !order.iter().any(solid) {
            return;
        }
        order.sort_by_key(|i| !solid(i));
        let solids: Vec<usize> = order.iter().copied().filter(solid).collect();
        // Those put first are of a pass of their own, before the rest: so a plan drawn again puts them there.
        self.mark();
        for i in solids {
            if let Some(s) = self.stages.get_mut(i) {
                *s = stage;
            }
        }
        put(&mut self.prims, from, &order);
        put(&mut self.owners, from, &order);
        put(&mut self.parts, from, &order);
        put(&mut self.pens, from, &order);
        put(&mut self.stages, from, &order);
        put(&mut self.drawers, from, &order);
        // Their subcategories with them, or a floor's framing lines would take another primitive's.
        let mut subs = self.take_subs();
        put(&mut subs, from, &order);
        self.subs = subs;
    }
    /// Each line marked [`BY_CATEGORY`] in the pen its owner's object style gives, cut or in projection as its part is: before
    /// a view's overrides set theirs.
    pub(crate) fn by_category(&mut self, style: impl Fn(Option<Id>, Option<&'static str>) -> ObjectStyle) {
        let subs = &self.subs;
        // An element's primitives come one after another: its style is asked once for them.
        let mut last: Option<(StyleKey, ObjectStyle)> = None;
        for (i, ((pen, owner), part)) in self.pens.iter_mut().zip(&self.owners).zip(&self.parts).enumerate() {
            if *pen == Some(BY_CATEGORY) {
                let key = (*owner, subs.get(i).copied().flatten());
                let st = match last {
                    Some((k, st)) if k == key => st,
                    _ => {
                        let st = style(key.0, key.1);
                        last = Some((key, st));
                        st
                    }
                };
                *pen = Some(if *part == Part::Cut { st.cut } else { st.projection });
            }
        }
    }
    /// `rings` filled, each turned the same way round, so where they overlap or meet they fill as one.
    pub(crate) fn fill(&mut self, rings: &[Vec<P2>], color: Rgb) {
        if rings.is_empty() {
            return;
        }
        let rings = rings
            .iter()
            .map(|r| {
                let mut r: Vec<P2> = if geom::area(r) < 0.0 { r.iter().rev().copied().collect() } else { r.clone() };
                r.dedup();
                r.iter().map(|p| self.view.px(*p)).collect()
            })
            .collect();
        self.push(Prim::Fill { rings, color });
    }
    /// `pts` joined in `pen`, as wide as it is on the paper the view stands for.
    pub(crate) fn line(&mut self, pts: &[P2], pen: Pen, color: Rgb, closed: bool) {
        let pts = pts.iter().map(|p| self.view.px(*p)).collect();
        self.stroke(pts, pen, color, None, closed);
    }
    /// [`Drawing::line`], dashed.
    pub(crate) fn dashed(&mut self, pts: &[P2], pen: Pen, color: Rgb, closed: bool) {
        let pts = pts.iter().map(|p| self.view.px(*p)).collect();
        let dash = self.dash(&DASHED);
        self.stroke(pts, pen, color, dash, closed);
    }
    /// A model line's dashes, `pattern` its on and off lengths in pixels of a sheet's drawing, on the paper this view stands
    /// for: they zoom with it, as its pens do ([`on_paper`]).
    pub(crate) fn dash(&self, pattern: &[f32]) -> Option<Vec<f32>> {
        on_paper(pattern, self.paper)
    }
    /// An annotation line's dashes (a grid's, a level's, a section's mark), as big as its lettering ([`Drawing::k`]).
    fn note_dash(&self, pattern: &[f32]) -> Option<Vec<f32>> {
        on_paper(pattern, self.k)
    }
    /// How many times [`sheet::DENSITY`] pixels a mm of the paper this view stands for is: what its pens, dashes and
    /// drafting patterns are sized by.
    pub(crate) fn paper(&self) -> f32 {
        self.paper
    }
    /// How many pixels wide `pen` draws here as the model: 0 for a hairline, which every painter draws as thin as it
    /// can. [`Drawing::weigh`] sizes annotation's at the end.
    pub(crate) fn width(&self, pen: Pen) -> f32 {
        (self.weights.mm(pen, false) * sheet::DENSITY) as f32 * self.paper
    }
    /// `px` pixels of annotation, as big as the view's scale makes them.
    pub(crate) fn px(&self, px: f32) -> f32 {
        px * self.k
    }

    /// The primitives pushed since `from`, grown `k` times about pixel `about`: annotation is laid out one pixel to the
    /// pixel and made as big as its view's scale says.
    fn grow(&mut self, from: usize, about: (f32, f32)) {
        let k = self.k;
        let at = |p: &mut (f32, f32)| *p = (about.0 + (p.0 - about.0) * k, about.1 + (p.1 - about.1) * k);
        for prim in self.prims.iter_mut().skip(from).filter(|_| k != 1.0) {
            if let Prim::Text { frame, .. } = prim {
                at(&mut frame.at);
                frame.k *= k;
            }
            for p in prim.paint_mut() {
                match p {
                    Prim::Fill { rings, .. } => rings.iter_mut().flatten().for_each(at),
                    Prim::Line { pts, .. } => pts.iter_mut().for_each(at),
                    _ => {}
                }
            }
        }
    }

    /// `text` centred on `at` px, capitals `height` px tall.
    pub(crate) fn text(&mut self, text: &str, at: (f32, f32), height: f32, color: Rgb) {
        self.text_turned(text, at, height, 0.0, color);
    }

    /// What's drawn cropped to the box from pixel `lo` to `hi`, but for the primitives of the
    /// elements `keep` takes.
    pub(crate) fn crop(&mut self, lo: (f32, f32), hi: (f32, f32), keep: impl Fn(Option<Id>) -> bool) {
        let subs = self.take_subs();
        let (prims, owners, parts) = (std::mem::take(&mut self.prims), std::mem::take(&mut self.owners), std::mem::take(&mut self.parts));
        let pens = std::mem::take(&mut self.pens);
        for ((((prim, owner), part), pen), sub) in prims.into_iter().zip(owners).zip(parts).zip(pens).zip(subs) {
            for piece in if keep(owner) { vec![prim] } else { prim.cropped(lo, hi) } {
                self.prims.push(piece);
                self.owners.push(owner);
                self.parts.push(part);
                self.pens.push(pen);
                self.subs.push(sub);
            }
        }
    }

    /// `text` centred on `(x, y)` px, capitals `height` px tall, turned `angle` radians clockwise
    /// on screen (y runs down).
    pub(crate) fn text_turned(&mut self, text: &str, (x, y): (f32, f32), height: f32, angle: f32, color: Rgb) {
        // Only this lettering path substitutes '?' directly. Notes have their own font fallback.
        let mut shown: String = text.chars().take(40).collect();
        if shown.chars().count() < text.chars().count() {
            shown.push('…');
        }
        for ch in text.chars() {
            if self.notes.len() >= 32 {
                break;
            }
            if !font::has(ch) {
                let note =
                    format!("Drawing lettering has no glyph for «{ch}» (U+{:04X}) in «{shown}»; drawn as a question mark (?)", ch as u32);
                if !self.notes.contains(&note) {
                    self.notes.push(note);
                }
            }
        }
        let (s, c) = angle.sin_cos();
        let w = font::width(text, height);
        let part = std::mem::replace(&mut self.part, Part::Text);
        for pts in font::strokes(text, -w / 2.0, height / 2.0, height) {
            let pts = pts.into_iter().map(|(a, b)| (x + a * c - b * s, y + a * s + b * c)).collect();
            self.push(Prim::Line { pts, width: (height / 10.0).max(1.0), color, dash: None, closed: false });
        }
        self.part = part;
    }

    /// The element drawn nearest the pixel `at`, within `tol` px. Inside a fill beats lying on a
    /// line, so a grid line along a wall doesn't hide the wall; of equally near ones the last
    /// drawn, which shows on top, wins.
    pub fn pick(&self, at: (f32, f32), tol: f32) -> Option<Id> {
        self.pick_all(at, tol).first().copied()
    }

    /// Every element drawn within `tol` px of `at`, in the order [`Drawing::pick`] prefers them:
    /// what Tab cycles through.
    pub fn pick_all(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.pick_all_of(at, tol, false)
    }

    /// [`Drawing::pick_all`] with what links build too, by the ids the views give them: what a dimension may measure to, as
    /// Revit's measure into a link (`Reference::link`). Nothing else picks them.
    pub fn pick_all_measured(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.pick_all_of(at, tol, true)
    }

    fn pick_all_of(&self, at: (f32, f32), tol: f32, linked: bool) -> Vec<Id> {
        self.pick_among(0..self.prims.len(), at, tol, linked)
    }

    /// [`Drawing::pick_all`] of a drawing that no longer changes (a window's, behind an `Arc`): through a grid of where its
    /// primitives are, made at the first pick, so a pick looks at those near `at` alone. A storey of the 100-storey tower draws
    /// 70,000 primitives, and the window picks under the pointer at every frame.
    pub fn pick_all_kept(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.pick_kept(at, tol, false)
    }

    /// [`Drawing::pick_all_measured`] as [`Drawing::pick_all_kept`] picks.
    pub fn pick_all_measured_kept(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.pick_kept(at, tol, true)
    }

    fn pick_kept(&self, at: (f32, f32), tol: f32, linked: bool) -> Vec<Id> {
        let grid = self.grid.get_or_init(|| pick::Grid::of(self));
        let picked = if grid.of_len(self.prims.len()) {
            self.pick_among(grid.near(at, tol), at, tol, linked)
        } else {
            self.pick_among(0..self.prims.len(), at, tol, linked)
        };
        // Its twin, which tests hold it to: every primitive looked at.
        #[cfg(test)]
        assert_eq!(
            picked,
            self.pick_among(0..self.prims.len(), at, tol, linked),
            "a pick among the primitives near isn't a pick among all"
        );
        picked
    }

    /// [`Drawing::pick_all_of`] among primitives `among`, in the order they are drawn.
    fn pick_among(&self, among: impl IntoIterator<Item = usize>, at: (f32, f32), tol: f32, linked: bool) -> Vec<Id> {
        let p = P2(f64::from(at.0), f64::from(at.1));
        let ring = |pts: &[(f32, f32)]| -> Vec<P2> { pts.iter().map(|&(x, y)| P2(f64::from(x), f64::from(y))).collect() };
        let edges = |pts: &[P2], closed: bool| {
            let open = pts.windows(2).filter_map(|w| match w {
                [a, b] => Some(geom::dist_to_segment(p, *a, *b)),
                _ => None,
            });
            let close = match (closed, pts.first(), pts.last()) {
                (true, Some(a), Some(b)) => Some(geom::dist_to_segment(p, *b, *a)),
                _ => None,
            };
            open.chain(close).fold(f64::INFINITY, f64::min)
        };
        // Each element's nearest primitive: its distance, and how late it's drawn.
        let mut near: std::collections::BTreeMap<Id, (f64, usize)> = std::collections::BTreeMap::new();
        let prims =
            among.into_iter().filter_map(|i| Some((i, self.prims.get(i)?))).flat_map(|(i, p)| p.paint().iter().map(move |p| (i, p)));
        for (order, prim) in prims {
            let owner = self.owners.get(order).copied().flatten();
            // What a link builds is drawn and snapped to, never picked, but by a dimension; the fills that union it are no
            // element's.
            let Some(id) = owner.filter(|id| *id != crate::link::UNION && (linked || !crate::link::is_linked(*id))) else { continue };
            let d = match prim {
                Prim::Fill { rings, .. } => {
                    let rings: Vec<Vec<P2>> = rings.iter().map(|r| ring(r)).collect();
                    if rings.iter().filter(|r| geom::contains(r, p)).count() % 2 == 1 {
                        -1.0
                    } else {
                        rings.iter().map(|r| edges(r, true)).fold(f64::INFINITY, f64::min)
                    }
                }
                Prim::Line { pts, width, closed, .. } => (edges(&ring(pts), *closed) - f64::from(*width) / 2.0).max(0.0),
                Prim::Image { at, width, height, rgba, angle, .. } => {
                    let q = if angle.is_finite() && *angle != 0.0 {
                        let (sin, cos) = snap_sin_cos(angle.sin_cos());
                        let (mx, my) = (f64::from(at.0) + f64::from(*width) / 2.0, f64::from(at.1) + f64::from(*height) / 2.0);
                        let (dx, dy) = (p.0 - mx, p.1 - my);
                        P2(mx + dx * f64::from(cos) + dy * f64::from(sin), my - dx * f64::from(sin) + dy * f64::from(cos))
                    } else {
                        p
                    };
                    drawn_near(q, (*at, *width, *height), rgba, tol)
                }
                Prim::Text { .. } => continue,
            };
            if d <= f64::from(tol) && near.get(&id).is_none_or(|&(b, _)| d <= b) {
                near.insert(id, (d, order));
            }
        }
        let mut found: Vec<(Id, (f64, usize))> = near.into_iter().collect();
        let top = |id: &Id| !self.on_top.contains(id);
        found.sort_by(|a, b| top(&a.0).cmp(&top(&b.0)).then(a.1.0.total_cmp(&b.1.0)).then(b.1.1.cmp(&a.1.1)));
        found.into_iter().map(|(id, _)| id).collect()
    }

    /// The elements drawn wholly inside the box between pixels `a` and `b`: Revit's window
    /// selection. With `crossing`, the ones it touches too.
    pub fn in_box(&self, a: (f32, f32), b: (f32, f32), crossing: bool) -> Vec<Id> {
        let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        let inside = |q: &(f32, f32)| (lo.0..=hi.0).contains(&q.0) && (lo.1..=hi.1).contains(&q.1);
        // Each element: whether all of it is inside, and whether any of it is.
        let mut seen: std::collections::BTreeMap<Id, (bool, bool)> = std::collections::BTreeMap::new();
        for (i, prim) in self.paint_prims() {
            let owner = self.owners.get(i).copied().flatten();
            let Some(id) = owner.filter(|id| !crate::link::is_linked(*id)) else { continue };
            let corners;
            let (rings, closed): (Vec<&[(f32, f32)]>, bool) = match prim {
                Prim::Fill { rings, .. } => (rings.iter().map(Vec::as_slice).collect(), true),
                Prim::Image { at, width, height, angle, .. } => {
                    corners = Prim::image_corners(*at, *width, *height, *angle);
                    (vec![corners.as_slice()], true)
                }
                Prim::Line { pts, closed, .. } => (vec![pts.as_slice()], *closed),
                Prim::Text { .. } => continue,
            };
            let all = rings.iter().all(|r| r.iter().all(inside));
            let any = rings.iter().any(|r| {
                let last = closed.then(|| (r.last(), r.first()));
                r.windows(2)
                    .filter_map(|w| Some((w.first()?, w.get(1)?)))
                    .chain(last.into_iter().filter_map(|(p, q)| Some((p?, q?))))
                    .any(|(p, q)| clips(*p, *q, lo, hi))
                    || r.iter().any(inside)
            });
            let e = seen.entry(id).or_insert((true, false));
            *e = (e.0 && all, e.1 || any);
        }
        seen.into_iter().filter(|(_, (all, any))| if crossing { *any } else { *all }).map(|(id, _)| id).collect()
    }
}

mod element_draw;
/// How far pixel point `p` is from the nearest pixel a picture (its corner, width and height) draws, of those within `tol`: -1
/// on one, and none where all within it are clear. A picture picks where it isn't clear: a scan's where its points are.
mod plan_draw;
mod raster_io;
mod views_draw;
#[allow(unused_imports)]
use element_draw::*;
#[allow(unused_imports)]
pub(crate) use element_draw::{DASHED, Raw, Redraw, detail_extent, on_paper, plan_raw, reference_lines, section_at_over_in};
pub use element_draw::{
    SectionOverlay, annotation, ceiling_plan, detail, detail_at, detail_fit, draw, draw_at, draw_ceiling, draw_ceiling_near, draw_near,
    draw_near_kept, section_at, section_at_over, section_png, section_png_noted,
};
#[allow(unused_imports)]
use plan_draw::*;
pub use plan_draw::{
    PreparationStats, SectionCard, SectionKept, SectionWork, crop_region, level_ends, plan, plan_fit, section, section_camera,
    section_card_cancellable, section_fit, section_fit_cancellable, section_fit_with, section_image, section_over, section_picture,
    section_picture_and_over, section_picture_and_over_with, section_picture_cancellable, section_picture_kept_cancellable,
    section_picture_with, sketch, view_angle,
};
#[allow(unused_imports)]
pub(crate) use plan_draw::{
    fit_turned, plan_extent, plan_shows, section_extent, section_heights, section_picture_in, sin_cos_degrees, tags_of_level,
};
#[allow(unused_imports)]
use raster_io::*;
pub use raster_io::{
    MAX_RASTER_PIXELS, NoteFrame, camera_at, detail_boundary_point, edge_at, edges_at, note_layout, pattern_line_at, png, raster, rgba,
    rgba_png, svg,
};
#[allow(unused_imports)]
pub(crate) use raster_io::{
    annotation_marks, annotation_symbol, detail_line, detail_members, family_plan, filled_region, frame_at, lettering, level_values, note,
    origin_marks, spaced,
};
#[allow(unused_imports)]
use views_draw::*;
pub use views_draw::{MAX_IMAGE_FILL, Swatch, pattern_swatch};
#[allow(unused_imports)]
pub(crate) use views_draw::{StairSubs, cap_fill, clip, plan_finish};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Session;
    use crate::units::Units;

    /// A plan drawn near its view shows what the whole plan shows there, pixel for pixel, and leaves out what lies far off:
    /// the sample house, and a row of rooms with doors, a floor and a tag 60 m east of it, seen from each, zoomed in and out.
    #[test]
    fn a_plan_drawn_near_its_view_shows_what_the_whole_plan_shows_there() {
        let mut s = Session::new();
        s.script(crate::sample::SAMPLE).unwrap();
        s.script(
            r#"wall {"points": [[60000, 0], [60000, 5000], [84000, 5000], [84000, 0]], "closed": true, "type": "Exterior - 300mm"}
            wall {"points": [[64000, 0], [64000, 5000]], "type": "Interior - 100mm"}
            wall {"points": [[72000, 0], [72000, 5000]], "type": "Interior - 100mm"}
            door {"at": [62000, 0], "type": "Single 800 x 2100"}
            door {"at": [64000, 2500], "type": "Single 800 x 2100"}
            floor {"boundary": [[60000, 0], [84000, 0], [84000, 5000], [60000, 5000]]}
            room {"point": [62000, 2500], "name": "Far"}
            room {"point": [78000, 2500], "name": "Farther"}
            tag {}"#,
        )
        .unwrap();
        let level = s.model.levels().into_iter().next().unwrap().0;
        let fit = plan_fit(&s.model, level, 600, 400, false);
        let mut fewer = false;
        for (zoom, at) in [(1.0, (fit.cx, fit.cy)), (4.0, (5000.0, 4000.0)), (8.0, (64000.0, 2500.0)), (3.0, (30000.0, 2000.0))] {
            let view = View { scale: fit.scale * zoom, cx: at.0, cy: at.1, ..fit };
            let (all, near) = (draw(&s.model, level, view), draw_near(&s.model, level, view));
            fewer |= near.prims.len() < all.prims.len();
            assert!(
                rgba(&all, None).unwrap() == rgba(&near, None).unwrap(),
                "zoom {zoom} at {at:?}: the plan near its view isn't the whole plan there"
            );
            let (all, near) = (draw_ceiling(&s.model, level, view), draw_ceiling_near(&s.model, level, view));
            assert!(
                rgba(&all, None).unwrap() == rgba(&near, None).unwrap(),
                "zoom {zoom} at {at:?}: the ceiling plan near its view isn't the whole one"
            );
        }
        assert!(fewer, "a plan near its view drew all of it everywhere");
    }

    fn text_carrier_frame_matches_fallback(d: &Drawing) {
        let mut seen = 0;
        for p in &d.prims {
            if let Prim::Text { frame, layout, fallback } = p {
                let mut fresh = Drawing::new(d.view);
                lettering_fallback(&mut fresh, layout, *frame, INK);
                let a: Vec<_> = fresh.prims.iter().flat_map(Prim::points).collect();
                let b: Vec<_> = fallback.iter().flat_map(Prim::points).collect();
                assert_eq!(a.len(), b.len());
                assert!(a.iter().zip(b).all(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) < 0.001));
                seen += 1;
            }
        }
        assert!(seen > 0);
    }

    #[test]
    fn a_turned_picture_keeps_its_middle() {
        let p =
            Prim::Image { at: (10.0, 20.0), width: 4, height: 2, rgba: vec![0; 4 * 2 * 4], ink: false, angle: std::f32::consts::FRAC_PI_2 };
        let mut pts = p.points();
        pts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // The plain corners (10,20), (14,20), (14,22), (10,22) turned a quarter about (12,21).
        assert_eq!(pts, vec![(11.0, 19.0), (11.0, 23.0), (13.0, 19.0), (13.0, 23.0)]);
    }

    #[test]
    fn text_carrier_angled_section_underlay_frame_matches_fallback() {
        let mut s = Session::new();
        let source = s.execute("section", &serde_json::json!({"start":[-1000,0], "end":[1000,0]})).unwrap()["id"].as_u64().unwrap();
        s.execute("text", &serde_json::json!({"view":source, "text":"AV note", "at":[1000,0], "angle":17})).unwrap();
        s.execute("underlay", &serde_json::json!({"view":"Level 1", "source":source, "angle":31, "hide_annotation":false})).unwrap();
        let view = View { angle: 0.0, scale: 0.1, cx: 0.0, cy: 0.0, width: 400, height: 300 };
        let under = crate::underlay::draw_cancellable(&s.model, None, 100000, view, &|| false).unwrap().unwrap();
        text_carrier_frame_matches_fallback(&under.drawing);
    }

    #[test]
    fn text_carrier_fallback_is_exact() {
        let mut s = Session::new();
        s.script(
            r#"text {"text":"note", "at":[0,0]}
            grid {"start":[0,-2000], "end":[0,8000]}"#,
        )
        .unwrap();
        let id = *s.model.elements.iter().find(|(_, e)| matches!(e, Element::Text(_))).unwrap().0;
        let grids = plan(&s.model, 100000, 400, 300);
        assert_eq!(grids.prims.iter().filter(|p| matches!(p, Prim::Text { .. })).count(), 1, "no grid-bubble carriers");
        s.execute(
            "graphics",
            &serde_json::json!({"view":100000,"elements":{id.to_string():{
                "projection":{"color":"#cc5511", "fill":"#1155cc", "weight":8}, "halftone":true
            }}}),
        )
        .unwrap();
        for font in [crate::text::SANS, crate::text::LETTERING] {
            let t = crate::text::TextType { font: font.into(), ..Default::default() };
            let layout = crate::text::layout(&t, "AV g\nNotes 123", &[crate::text::Style { underline: true, ..Default::default() }]);
            let frame = NoteFrame { at: (24.0, 30.0), k: 5.0, angle: 0.3 };
            let view = View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 240, height: 160 };
            let make = |wrapped| {
                let mut d = Drawing::new(view);
                d.own(Some(100010));
                d.push(Prim::Fill { rings: vec![vec![(0.0, 0.0), (220.0, 0.0), (220.0, 150.0), (0.0, 150.0)]], color: POCHE });
                d.own(Some(id));
                if wrapped {
                    super::lettering(&mut d, &layout, frame, INK);
                } else {
                    lettering_fallback(&mut d, &layout, frame, INK);
                }
                d.own(Some(100012));
                d.stroke(vec![(30.0, 40.0), (160.0, 40.0)], Pen::PROJECTION, REFERENCE_PLANE, None, false);
                d
            };
            let (mut wrapped, mut plain) = (make(true), make(false));
            assert_eq!(wrapped.prims.len(), 3);
            let Prim::Text { layout: carried, frame: placed, .. } = &wrapped.prims[1] else { panic!("no text carrier") };
            assert_eq!((&**carried, *placed), (&layout, frame));
            let same = |a: &Drawing, b: &Drawing| {
                assert_eq!(svg(a), svg(b));
                assert_eq!(rgba(a, None).unwrap(), rgba(b, None).unwrap());
                for x in (10..180).step_by(7) {
                    for y in (15..120).step_by(7) {
                        assert_eq!(a.pick_all((x as f32, y as f32), 2.0), b.pick_all((x as f32, y as f32), 2.0));
                    }
                }
                for crossing in [true, false] {
                    assert_eq!(a.in_box((20.0, 20.0), (100.0, 80.0), crossing), b.in_box((20.0, 20.0), (100.0, 80.0), crossing));
                }
                assert_eq!(crate::pdf::pdf(&[(a, P2(48.0, 32.0))]), crate::pdf::pdf(&[(b, P2(48.0, 32.0))]));
            };
            same(&wrapped, &plain);
            same(&wrapped.cropped((42.0, 35.0), (142.0, 90.0)).0, &plain.cropped((42.0, 35.0), (142.0, 90.0)).0);
            for d in [&mut wrapped, &mut plain] {
                d.prims = std::mem::take(&mut d.prims).into_iter().map(|p| p.moved(7.0, -4.0)).collect();
            }
            same(&wrapped, &plain);
            text_carrier_frame_matches_fallback(&wrapped);
            text_carrier_frame_matches_fallback(&wrapped.cropped((-10.0, -10.0), (250.0, 170.0)).0);
            let mut grown = make(true);
            grown.k = 1.7;
            grown.grow(0, (13.0, 19.0));
            text_carrier_frame_matches_fallback(&grown);
            let setup = crate::export::page::PageSetup { colour: crate::export::page::Colour::Grey, hairlines: true, ..Default::default() };
            same(&crate::export::formats::styled(&wrapped, &setup).unwrap(), &crate::export::formats::styled(&plain, &setup).unwrap());
            for d in [&mut wrapped, &mut plain] {
                Look::of(&s.model, 100000).dress(d);
            }
            same(&wrapped, &plain);
        }
    }

    #[test]
    fn a_plan_is_fitted_where_its_drawing_stands_without_being_drawn() {
        let s = house();
        for (id, _) in s.model.levels() {
            for (w, h) in [(800, 600), (1600, 1000), (240, 160)] {
                assert_eq!(plan_fit(&s.model, id, w, h, false), plan(&s.model, id, w, h).view, "{id} {w} x {h}");
                assert_eq!(plan_fit(&s.model, id, w, h, true), ceiling_plan(&s.model, id, w, h).view, "{id} {w} x {h} up");
            }
        }
    }

    /// A room type's colour fills its rooms' regions on the plan, under their names, and a project file keeps it.
    #[test]
    fn a_rooms_colour_fills_its_region_on_the_plan_and_the_file_keeps_it() {
        let mut s = house();
        let room = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Room(_))).map(|(id, _)| *id).unwrap();
        let level = s.model.levels()[0].0;
        let view = View { angle: 0.0, scale: 0.05, cx: 4000.0, cy: 3000.0, width: 800, height: 600 };
        let fills = |m: &Model| {
            draw(m, level, view).prims.iter().filter(|p| matches!(p, Prim::Fill { color, .. } if *color == Rgb(200, 120, 40))).count()
        };
        assert_eq!(fills(&s.model), 0);
        // The colour is its type's; a room has none of its own.
        assert!(s.execute("modify", &serde_json::json!({"ids": [room], "colour": [200, 120, 40]})).unwrap_err().contains("its type's"));
        s.execute("type", &serde_json::json!({"category": "room", "name": "Standard", "colour": [200, 120, 40]})).unwrap();
        assert_eq!(fills(&s.model), 1, "its region, in its colour");
        let (back, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty() && fills(&back) == 1, "{left_out:?}");
    }

    /// F10: a family window whose void runs straight through the wall (its slice a rectangle from face to face, no corner
    /// between) draws both jambs across the wall, heavy, as one whose slice has a point in the wall's middle does.
    #[test]
    fn a_void_straight_through_the_wall_draws_both_jambs() {
        let mut s = Session::new();
        s.script(include_str!("../../../ci/family-window.txt")).unwrap();
        let level = s.model.levels()[0].0;
        let view = View { angle: 0.0, scale: 0.2, cx: 4000.0, cy: 0.0, width: 800, height: 600 };
        let d = draw(&s.model, level, view);
        // The south window, 1200 x 1500 at 4000: its jambs at 3400 and 4600, from the exterior face (y -100) to the interior's.
        for x in [3400.0, 4600.0] {
            let across = d.prims.iter().any(|p| match p {
                Prim::Line { pts, width, .. } if pts.len() == 2 && *width >= 2.0 => {
                    let (a, b) = (view.mm(pts[0]), view.mm(pts[1]));
                    (a.0 - x).abs() < 1.0 && (b.0 - x).abs() < 1.0 && (a.1 - b.1).abs() > 190.0
                }
                _ => false,
            });
            assert!(across, "a jamb across the wall at {x}");
        }
    }

    /// A room's colour lies behind the model, as Revit's colour fill does: a floor's solid fill doesn't hide it, the floor's
    /// pattern lines and whatever stands in the room are drawn over it.
    #[test]
    fn a_rooms_colour_is_under_the_model_and_over_a_floors_solid_fill() {
        let mut s = house();
        let level = s.model.levels()[0].0;
        s.script(
            r#"floor {"boundary": [[0,0],[8000,0],[8000,6000],[0,6000]]}
               column {"at": [6000, 4500]}
               type {"category": "room", "name": "Standard", "colour": [255, 0, 255]}"#,
        )
        .unwrap();
        let style = serde_json::json!({
            "foreground": {"pattern": "Horizontal", "color": [0, 0, 0]},
            "background": {"pattern": "Solid fill", "color": [255, 128, 64]}
        });
        s.execute("graphics", &serde_json::json!({"view": "Level 1", "categories": {"floor": {"projection": style}}})).unwrap();
        let d = draw(&s.model, level, View { angle: 0.0, scale: 0.1, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 });
        let pm = tiny_skia::Pixmap::decode_png(&png(&d).unwrap()).unwrap();
        // The room's inside, clear of its walls, its name and the column.
        let (lo, hi) = (d.view.px(P2(500.0, 2000.0)), d.view.px(P2(3000.0, 500.0)));
        let (mut pink, mut orange, mut black) = (0, 0, 0);
        for y in lo.1.min(hi.1) as u32..lo.1.max(hi.1) as u32 {
            for x in lo.0 as u32..hi.0 as u32 {
                let c = pm.pixel(x, y).unwrap();
                match (c.red(), c.green(), c.blue()) {
                    (255, 0, 255) => pink += 1,
                    (255, 128, 64) => orange += 1,
                    // A thin line's pixels are its ink mixed with what is under it.
                    _ => black += 1,
                }
            }
        }
        assert_eq!(orange, 0, "the floor's solid fill is under the room's colour");
        assert!(pink > 10_000, "the room's colour shows: {pink}");
        assert!(black > 500, "the floor's pattern lines are over it: {black}");
        let column = pixel(&png(&d).unwrap(), d.view.px(P2(6000.0, 4500.0)));
        assert_ne!(column, (255, 0, 255), "a column in the room is over its colour");
        // Where no room is, the floor's solid fill is seen as before.
        s.execute("type", &serde_json::json!({"category": "room", "name": "Standard", "colour": null})).unwrap();
        let d = draw(&s.model, level, d.view);
        assert_eq!(pixel(&png(&d).unwrap(), d.view.px(P2(1000.0, 1020.0))), (255, 128, 64));
    }

    fn house() -> Session {
        let mut s = Session::new();
        s.script(
            r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               door {"at": [2000, 0]}
               window {"at": [8000, 3000]}
               room {"point": [4000, 3000], "name": "Living"}
               grid {"start": [0, -2000], "end": [0, 8000]}"#,
        )
        .unwrap();
        s
    }

    fn pixel(png: &[u8], (x, y): (f32, f32)) -> (u8, u8, u8) {
        let pm = tiny_skia::Pixmap::decode_png(png).unwrap();
        let c = pm.pixel(x as u32, y as u32).unwrap();
        (c.red(), c.green(), c.blue())
    }

    /// Without its lookup a model finds its levels and hosts by going through every element, for each element it prepares:
    /// 116 s for the 100-storey tower, not 2 s. Every way of making a work builds it first.
    #[test]
    fn a_works_elements_are_in_id_order_and_each_finds_its_box() {
        let m = crate::sample::tower::drawn(crate::sample::tower::Plate::SMALL, 2, Default::default()).unwrap();
        for work in [SectionWork::new(&m), SectionWork::new_deferred(&m), SectionCache::default().work(&m)] {
            assert!(work.placed.windows(2).all(|w| w[0].0 < w[1].0), "by id, as a box is searched for");
            for ((id, _), b) in work.placed.iter().zip(&work.boxes) {
                assert_eq!(work.box_of(*id), b.as_ref());
            }
        }
    }

    #[test]
    fn every_section_work_prepares_on_a_built_lookup() {
        let s = house();
        let never = || false;
        type Maker<'a> = (&'a str, &'a dyn Fn(&Model));
        let makers: [Maker; 5] = [
            ("new", &|m| drop(SectionWork::new(m))),
            ("new_cancellable", &|m| drop(SectionWork::new_cancellable(m, &never))),
            ("new_deferred", &|m| drop(SectionWork::new_deferred(m))),
            ("new_deferred_cancellable", &|m| drop(SectionWork::new_deferred_cancellable(m, &never))),
            ("SectionCache::work", &|m| drop(SectionCache::default().work(m))),
        ];
        for (name, make) in makers {
            let bare = (*s.model).clone();
            assert!(bare.derived.made(&bare.elements).is_none(), "a copy starts without its lookup");
            make(&bare);
            assert!(bare.derived.made(&bare.elements).is_some(), "{name} prepared without the model's lookup");
        }
    }

    #[test]
    fn deferred_component_queries_keep_the_full_geometry_oracles() {
        let mut s = house();
        s.execute("component", &serde_json::json!({"family":"Desk","type":"1400 x 700","at":[4000,3000],"offset":300})).unwrap();
        let id = s.execute("section", &serde_json::json!({"start":[-1000,-1000],"end":[9000,-1000]})).unwrap()["id"].as_u64().unwrap();
        let work = SectionWork::new_deferred(&s.model);
        let view = section_fit_with(&s.model, &work, id, 400, 300);
        let overlay = SectionOverlay::new(&s.model, &work, id, view);
        let picture = section_picture_with(&s.model, &work, id, view, &[]).unwrap();
        assert!(!png(&overlay.draw(&s.model, Some(&picture))).unwrap().is_empty());
        assert_eq!(work.preparation_stats().resolved_components, 0);
    }

    #[test]
    fn cancelled_section_stages_do_not_publish_partial_geometry_or_pictures() {
        let mut s = house();
        let id = s.execute("section", &serde_json::json!({"start": [-1000,3000], "end": [9000,3000]})).unwrap()["id"].as_u64().unwrap();
        assert!(SectionWork::new_cancellable(&s.model, &|| true).is_none());
        let calls = std::sync::atomic::AtomicUsize::new(0);
        assert!(SectionWork::new_cancellable(&s.model, &|| calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 3).is_none());
        assert!(calls.load(std::sync::atomic::Ordering::Relaxed) <= 6, "geometry must stop within a few cancellation checkpoints");
        let work = SectionWork::new(&s.model);
        let view = section_fit(&s.model, id, 400, 300);
        assert!(SectionOverlay::new_cancellable(&s.model, &work, id, view, &|| true).is_none());
        assert!(section_picture_cancellable(&s.model, &work, id, view, &[], &|| true).is_none());
        let picture = section_picture_cancellable(&s.model, &work, id, view, &[], &|| false).unwrap();
        picture.same_as(&section_picture(&s.model, id, view, &[]).unwrap()).unwrap();
    }

    #[test]
    fn retained_section_tints_match_fresh_pictures_and_region_ink() {
        let mut s = house();
        let id = s.execute("section", &serde_json::json!({"start": [-1000,3000], "end": [9000,3000]})).unwrap()["id"].as_u64().unwrap();
        s.execute(
            "filled_region",
            &serde_json::json!({"view": id, "type": "Crosshatch", "sketch": [
                [[0,0],[10000,0]], [[10000,0],[10000,4000]], [[10000,4000],[0,4000]], [[0,4000],[0,0]]
            ]}),
        )
        .unwrap();
        let view = section_fit(&s.model, id, 400, 300);
        let work = SectionWork::new(&s.model);
        let overlay = SectionOverlay::new(&s.model, &work, id, view);
        for (level, ends) in overlay.levels() {
            assert_eq!(Some(*ends), level_ends(&s.model, *level, id));
        }
        let mut image = section_picture(&s.model, id, view, &[]).unwrap();
        let original = image.rgba.clone();
        let visible: Vec<_> = image.shows().into_iter().collect();
        assert!(!visible.is_empty());
        let mut paints: Vec<_> = visible.iter().map(|id| vec![(*id, Rgb(37, 99, 235))]).collect();
        paints.push(visible.iter().map(|id| (*id, Rgb(220, 40, 60))).collect());
        paints.push(vec![]);
        for tints in paints {
            assert!(image.retint_section(&tints));
            if !tints.is_empty() {
                assert_ne!(image.rgba, original, "the fixture must exercise tinted pixels");
            }
            let fresh = section_picture(&s.model, id, view, &tints).unwrap();
            image.same_as(&fresh).unwrap();
            assert_eq!(png(&overlay.draw(&s.model, Some(&image))).unwrap(), png(&section_over(&s.model, id, view, &fresh)).unwrap());
        }
        assert_eq!(image.rgba, original, "clearing selection restores the original paint");
    }

    #[test]
    fn plans_fill_cut_walls_with_poche_and_open_them_at_doors() {
        let s = house();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        assert_eq!(pixel(&png, d.view.px(P2(6000.0, 0.0))), (POCHE.0, POCHE.1, POCHE.2), "solid wall");
        assert_eq!(pixel(&png, d.view.px(P2(2000.0, 0.0))), (255, 255, 255), "the door's gap");
        assert_eq!(pixel(&png, d.view.px(P2(1000.0, 5000.0))), (255, 255, 255), "the room, away from its tag");
    }

    #[test]
    fn wall_corners_close_solid_without_a_notch() {
        let s = house();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        // Where the top and right walls overlap, and the square their ends stretch over, inside their outline.
        assert_eq!(pixel(&png, d.view.px(P2(8000.0, 6000.0))), (POCHE.0, POCHE.1, POCHE.2));
        assert_eq!(pixel(&png, d.view.px(P2(8020.0, 6020.0))), (POCHE.0, POCHE.1, POCHE.2));
    }

    /// Every pixel of the plan inside `outline` (`MARGIN` mm in from its edge, where its own inked edge ends) is poche: nothing is
    /// drawn inside a column.
    fn solid_inside(d: &Drawing, png: &[u8], outline: &[P2], what: &str) {
        let (lo, hi) = outline.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
            (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
        });
        // Decoded once: `pixel` would decode the picture for each point.
        let pm = tiny_skia::Pixmap::decode_png(png).unwrap();
        let (mut x, mut seen) = (lo.0 + MARGIN, 0);
        while x < hi.0 - MARGIN {
            let mut y = lo.1 + MARGIN;
            while y < hi.1 - MARGIN {
                if geom::contains(outline, P2(x, y)) {
                    let (px, py) = d.view.px(P2(x, y));
                    let c = pm.pixel(px as u32, py as u32).unwrap();
                    assert_eq!((c.red(), c.green(), c.blue()), (POCHE.0, POCHE.1, POCHE.2), "{what}: ({x}, {y}) is inked");
                    seen += 1;
                }
                y += 10.0;
            }
            x += 10.0;
        }
        assert!(seen > 100, "{what}: only {seen} points were looked at");
    }

    #[test]
    fn a_wall_that_meets_a_column_leaves_the_column_solid_and_unlined() {
        let mut s = Session::new();
        // A 300 x 300 column at 3000, 0. A plain wall runs into it from the west, ending at its centre; a layered one (a finish layer
        // and a structure layer, 150 mm each, which draw a line between them) starts at its right edge's middle, flush with it, and runs east;
        // a third runs right through it, north to south.
        s.script(
            r#"type {"category": "wall", "name": "Cavity", "layers": [{"function": "finish", "thickness": 150}, {"function": "structure", "thickness": 150}]}
               type {"category": "column", "name": "Square 300", "width": 300, "depth": 300}
               column {"at": [3000, 0], "type": "Square 300"}
               wall {"points": [[0, 0], [3000, 0]], "type": "Generic - 200mm"}
               wall {"points": [[3150, 0], [6000, 0]], "type": "Cavity"}
               wall {"points": [[3000, -2000], [3000, 2000]], "type": "Cavity"}"#,
        )
        .unwrap();
        let column = s.model.elements.values().find(|e| e.column().is_some()).unwrap();
        let outline = s.model.column_outline(column);
        let d = plan(&s.model, 100000, 1600, 500);
        let png = png(&d).unwrap();
        solid_inside(&d, &png, &outline, "the column");
        // And where the flush wall's end meets the column's edge there is no seam either, on its structure side (the finish side is
        // the layer's own tint, and the line between the layers, at 0, starts there).
        for (x, y) in [(3140.0, -100.0), (3140.0, -50.0), (3150.0, -100.0), (3150.0, -50.0)] {
            assert_eq!(pixel(&png, d.view.px(P2(x, y))), (POCHE.0, POCHE.1, POCHE.2), "no seam at {x}, {y}");
        }
    }

    #[test]
    fn walls_meet_at_any_angle_without_a_seam_and_show_their_layers_and_arcs() {
        let mut s = Session::new();
        s.script(
            r#"type {"category": "wall", "name": "Cavity", "layers": [{"function": "finish", "thickness": 100}, {"function": "structure", "thickness": 200}]}
               wall {"points": [[0, 0], [0, 4000], [4000, 6309.401]], "type": "Cavity"}
               wall {"points": [[6000, 0], [10000, 0]], "arc": 90}"#,
        )
        .unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        let at = |x: f64, y: f64| pixel(&png, d.view.px(P2(x, y)));
        // Where the two walls meet at 120°, solid: no seam down their mitre.
        assert_eq!(at(0.0, 4000.0), (POCHE.0, POCHE.1, POCHE.2));
        // Going north, its exterior is west: the finish there lighter than the structure, a line between.
        assert_eq!((at(-100.0, 2000.0), at(50.0, 2000.0)), ((LIGHT_POCHE.0, LIGHT_POCHE.1, LIGHT_POCHE.2), (POCHE.0, POCHE.1, POCHE.2)));
        assert!(at(-50.0, 2000.0).0 < 100);
        // A quarter circle turning left from west to east bulges south: its crown solid, its chord's middle clear.
        assert_eq!((at(8000.0, 2000.0 - 2828.427), at(8000.0, 0.0)), ((POCHE.0, POCHE.1, POCHE.2), (PAPER.0, PAPER.1, PAPER.2)));
    }

    #[test]
    fn a_plan_of_another_level_leaves_these_walls_out() {
        let s = house();
        let d = plan(&s.model, 100001, 800, 600);
        assert!(!d.prims.is_empty(), "the grid and the view title still show");
        assert!(!d.prims.iter().any(|p| matches!(p, Prim::Fill { color, .. } if *color == POCHE)));
    }

    #[test]
    fn a_plan_drawn_at_a_given_view_maps_the_model_through_it() {
        let s = house();
        let fitted = plan(&s.model, 100000, 800, 600);
        let window = draw(&s.model, 100000, fitted.view);
        let n = window.prims.len();
        assert!(n < fitted.prims.len() && fitted.owners[..n] == window.owners[..], "the same display list, with an image's title after it");
        assert!(fitted.owners[n..].iter().all(Option::is_none));
        // Zoomed in twice on the house's top right corner: the corner lands mid-image.
        let view = View { scale: fitted.view.scale * 2.0, cx: 8000.0, cy: 6000.0, ..fitted.view };
        let png = png(&draw(&s.model, 100000, view)).unwrap();
        assert_eq!(pixel(&png, (400.0, 300.0)), (POCHE.0, POCHE.1, POCHE.2));
        let back = view.mm(view.px(P2(1234.0, -567.0)));
        assert!(back.dist(P2(1234.0, -567.0)) < 0.01, "{back:?}");
    }

    #[test]
    fn an_image_of_a_plan_letters_its_name_and_the_window_and_a_sheet_do_not() {
        let s = house();
        // The lettering is lines of no element's, drawn last.
        let title = |d: &Drawing| d.owners.last() == Some(&None);
        let fitted = plan(&s.model, 100000, 800, 600);
        assert!(title(&fitted), "an image names its view at its bottom left");
        assert!(title(&ceiling_plan(&s.model, 100000, 800, 600)));
        assert!(!title(&draw(&s.model, 100000, fitted.view)), "the tab names it in the window");
        assert!(!title(&draw_ceiling(&s.model, 100000, fitted.view)));
        assert!(!title(&draw_at(&s.model, 100000, fitted.view, 1.0)), "and the viewport under it on a sheet");
    }

    #[test]
    fn every_primitive_names_the_element_it_draws() {
        let s = house();
        let d = plan(&s.model, 100000, 800, 600);
        assert_eq!(d.owners.len(), d.prims.len());
        // Walls 100002 to 100005, then the door, the window, the room and the grid.
        for id in 100_002..=100_009 {
            assert!(d.owners.contains(&Some(id)), "element {id} draws nothing");
        }
        assert_eq!(d.owners.last(), Some(&None), "the view title belongs to no element");
    }

    #[test]
    fn pick_finds_the_element_drawn_nearest_a_point() {
        let s = house();
        let d = plan(&s.model, 100000, 800, 600);
        let at = |x, y| d.view.px(P2(x, y));
        assert_eq!(d.pick(at(2000.0, 0.0), 4.0), Some(100006), "the door, drawn over its wall");
        assert_eq!(d.pick(at(6000.0, 0.0), 4.0), Some(100002), "the wall");
        assert_eq!(d.pick(at(0.0, 3000.0), 4.0), Some(100005), "the wall, under a grid line on its centre line");
        let (x, y) = at(6000.0, -100.0);
        assert_eq!(d.pick((x, y + 3.0), 4.0), Some(100002), "just outside the wall's face");
        assert_eq!(d.pick(at(8000.0, 3000.0), 4.0), Some(100007), "the window");
        assert_eq!(d.pick(at(4000.0, 3000.0), 10.0), Some(100008), "the room, by its tag");
        assert_eq!(d.pick(at(0.0, -1500.0), 4.0), Some(100009), "the grid line");
        assert_eq!(d.pick(at(4000.0, 1200.0), 4.0), None, "the floor of the room, away from its tag");
    }

    #[test]
    fn pick_all_lists_what_is_near_and_boxes_select_inside_or_crossing() {
        let s = house();
        let d = plan(&s.model, 100000, 800, 600);
        let at = |x, y| d.view.px(P2(x, y));
        assert_eq!(d.pick_all(at(2000.0, 0.0), 4.0), [100006, 100002], "the door, then its wall: Tab's order");
        // A box around the window, across the wall it's in.
        let (a, b) = (at(7000.0, 2000.0), at(9000.0, 4000.0));
        assert_eq!(d.in_box(a, b, false), [100007], "a window selects what is all inside");
        assert_eq!(d.in_box(b, a, true), [100003, 100007], "a crossing box also what it touches");
    }

    #[test]
    fn a_tag_on_a_wall_or_a_room_draws_its_label_as_plain_text_over_the_plan() {
        let mut s = house();
        // The wall's type, and the room's area, each a little up and to the right of the point it names.
        let first = |cat: &str| s.model.elements.iter().find(|(_, e)| e.category() == cat).map(|(id, _)| *id).unwrap();
        let (wall_id, room_id) = (first("wall"), first("room"));
        s.script(&format!("tag {{\"ids\": [{wall_id}], \"leader\": true}}\ntag {{\"ids\": [{room_id}], \"label\": \"Area\"}}")).unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        let tag_on = |host: Id| {
            s.model.elements.iter().find_map(|(id, e)| match e {
                Element::Tag(t) if t.host == s.model.guid(host) => Some((*id, s.model.anchor(host).unwrap() + t.offset)),
                _ => None,
            })
        };
        let (wall, room) = (tag_on(wall_id), tag_on(room_id));
        let ((wall_tag, wall_head), (room_tag, room_head)) = (wall.unwrap(), room.unwrap());
        assert_eq!((wall_head, room_head), (P2(4400.0, 400.0), P2(4400.0, 3400.0)));
        // Picked where it is drawn, and no box round it: the paper fill stops short of a ring the way a door's box has.
        assert_eq!(d.pick(d.view.px(wall_head), 2.0), Some(wall_tag));
        assert_eq!(d.pick(d.view.px(room_head), 2.0), Some(room_tag));
        let (x, y) = d.view.px(wall_head);
        let (r, g, b) = pixel(&png, (x, y - 8.0));
        assert!(r > 200 && g > 200 && b > 200, "no box above a plain label: {:?}", (r, g, b));
        // Its leader runs from the wall's middle up to the label.
        let (lx, ly) = d.view.px(P2(4200.0, 200.0));
        let (r, g, b) = pixel(&png, (lx, ly));
        assert!(r < 200 && g < 200 && b < 200, "the leader line");
    }

    #[test]
    fn dimensions_and_tags_draw_over_the_plan() {
        let mut s = house();
        // The outer faces of the left and right walls, measured below the house; then every door and window tagged.
        s.script("dimension {\"refs\": [[-100, 3000], [8100, 3000]], \"at\": [4000, -1500]}\ntag {}").unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        let dark = |at: (f32, f32)| {
            let (r, g, b) = pixel(&png, at);
            r < 200 && g < 200 && b < 200
        };
        assert!(dark(d.view.px(P2(1000.0, -1500.0))), "the dimension line");
        assert!(dark(d.view.px(P2(-100.0, -1000.0))), "a witness line, down from the left wall's outer face");
        assert_eq!(d.pick(d.view.px(P2(1000.0, -1500.0)), 4.0), Some(100010));
        // The door's tag, a box outside the wall (the door swings in). The window faces its wall's
        // exterior side, its left: this house is drawn counter-clockwise, so that's in, and so is its tag.
        let (x, y) = d.view.px(P2(2000.0, -500.0));
        assert!(dark((x, y - 8.0)), "the top of the door tag's box");
        assert_eq!(d.pick((x, y), 2.0), Some(100011));
        assert_eq!(d.pick(d.view.px(P2(7500.0, 3000.0)), 2.0), Some(100012));
    }

    /// The house with a section (11) across it, west to east at y = 3000 so it looks north, and
    /// the South elevation (12).
    fn cut() -> Session {
        let mut s = house();
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}\nelevation {\"facing\": \"south\"}").unwrap();
        s
    }

    #[test]
    fn sections_cut_walls_in_poche_and_show_what_is_beyond() {
        let s = cut();
        let view = section_fit(&s.model, 100010, 800, 600);
        let png = section_png(&s.model, 100010, view).unwrap();
        // Along the section from its start at x = -1000; up from Level 1.
        let at = |x: f64, z: f64| view.px(P2(x + 1000.0, z));
        assert_eq!(pixel(&png, at(40.0, 1500.0)), (POCHE.0, POCHE.1, POCHE.2), "the west wall, cut (beside grid 1, on its centre line)");
        assert_eq!(pixel(&png, at(4000.0, 1500.0)), (255, 255, 255), "the north wall beyond, in hidden line");
        let d = section(&s.model, 100010, view);
        assert_eq!(d.pick(at(0.0, 1500.0), 2.0), Some(100005), "the cut is the wall's to pick");
        assert_eq!(d.pick(at(4000.0, 3000.0), 3.0), Some(100001), "Level 2's line");
        assert_eq!(d.pick(at(0.0, 3200.0), 3.0), Some(100009), "grid 1, where it crosses the section");
    }

    #[test]
    fn a_wall_cut_in_section_draws_the_pen_it_draws_cut_in_plan() {
        let s = cut();
        let view = section_fit(&s.model, 100010, 800, 600);
        let d = section(&s.model, 100010, view);
        let widest = (d.prims.iter().zip(&d.owners))
            .filter_map(|(p, o)| match p {
                Prim::Line { width, .. } if *o == Some(100005) => Some(*width),
                _ => None,
            })
            .fold(0.0, f32::max);
        assert!((widest - d.width(Pen::CUT)).abs() < 1e-4, "{widest} against {}", d.width(Pen::CUT));
    }

    #[test]
    fn elevations_show_the_walls_they_look_at_and_cut_nothing() {
        let s = cut();
        let Some(Element::Elevation(e)) = s.model.elements.get(100011) else { panic!("no elevation") };
        let start = e.start;
        let view = section_fit(&s.model, 100011, 800, 600);
        let png = section_png(&s.model, 100011, view).unwrap();
        // The south wall's face, between the door and the corner, from the south.
        let p = view.px(P2(6000.0 - start.0, 1500.0));
        assert_eq!(pixel(&png, p), (255, 255, 255));
        let d = section(&s.model, 100011, view);
        assert!(d.prims.iter().all(|p| !matches!(p, Prim::Fill { color, .. } if *color == POCHE)), "no cut");
        assert_eq!(d.pick(view.px(P2(0.0 - start.0, 3200.0)), 3.0), Some(100009), "grid 1 runs into what it sees");
        assert_eq!(
            view3d::Scene::new(&s.model)
                .cut(&section_camera(&s.model, 100011, view).unwrap().0, &section_camera(&s.model, 100011, view).unwrap().1, &[])
                .pick(f64::from(p.0), f64::from(p.1)),
            Some(100_002)
        );
    }

    #[test]
    fn a_plan_draws_a_grid_as_a_technical_drawing_draws_an_axis() {
        let s = house();
        let d = plan(&s.model, 100000, 800, 600);
        let dash = d
            .prims
            .iter()
            .zip(&d.owners)
            .find_map(|(p, o)| match p {
                Prim::Line { dash: Some(dash), .. } if *o == Some(100009) => Some(dash.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("grid 1's line"));
        // ISO 128-23 draws an axis as a long dash and a dot, never a plain dash, which reads as a hidden edge.
        assert_eq!(dash.len(), 4, "a long dash, a gap, a dot, a gap: {dash:?}");
        assert!(dash[2] < dash[0] / 4.0, "the dot is a dot, not a third dash: {dash:?}");
    }

    #[test]
    fn plans_mark_sections_and_elevations() {
        let s = cut();
        let d = plan(&s.model, 100000, 800, 600);
        assert_eq!(d.pick(d.view.px(P2(-500.0, 3000.0)), 3.0), Some(100010), "the section's line");
        let Some(Element::Elevation(e)) = s.model.elements.get(100011) else { panic!("no elevation") };
        let mid = e.start + (e.end - e.start) * 0.5;
        assert_eq!(d.pick(d.view.px(mid), 3.0), Some(100011), "the elevation's marker");
    }

    #[test]
    fn plans_cut_columns_draw_stairs_and_show_roofs_from_both_sides() {
        let mut s = house();
        // Walls 3 to 6, door 7, window 8, room 9, grid 10; then a column 11, a stair 12 and a roof 13.
        s.script("column {\"at\": [6000, 4000]}\nstair {\"start\": [1000, 1500], \"end\": [1000, 2500]}\nroof {}").unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        assert_eq!(pixel(&png, d.view.px(P2(6000.0, 4000.0))), (POCHE.0, POCHE.1, POCHE.2), "the column, cut");
        // The stair: its first treads, and its arrow up the middle.
        assert_eq!(d.pick(d.view.px(P2(1400.0, 1500.0 + 280.0)), 2.0), Some(100011), "a tread");
        // The roof overhead, dashed, from below; seen from its own level, its hips run to the corners.
        assert_eq!(d.pick(d.view.px(P2(4000.0, -600.0)), 2.0), Some(100012), "the roof's edge, overhead");
        let up = plan(&s.model, 100001, 800, 600);
        let corner = up.view.px(P2(-600.0, -600.0));
        let hip = up.view.px(P2(-600.0 + 600.0, -600.0 + 600.0));
        assert_eq!(up.pick(((corner.0 + hip.0) / 2.0, (corner.1 + hip.1) / 2.0), 2.0), Some(100012), "a hip");
    }

    #[test]
    fn sections_cut_roofs_along_their_slope() {
        let mut s = house();
        s.script("roof {}\nsection {\"start\": [4000, -2000], \"end\": [4000, 8000]}").unwrap();
        // The roof 11, the section 12 (running north, looking west): its cut of the roof at the ridge.
        let view = section_fit(&s.model, 100011, 800, 600);
        let d = section(&s.model, 100011, view);
        let ridge = 3000.0 + 3100.0 * 30f64.to_radians().tan();
        let at = view.px(P2(2000.0 + 3000.0, ridge + 100.0));
        assert_eq!(d.pick(at, 2.0), Some(100010));
        let png = section_png(&s.model, 100011, view).unwrap();
        assert_eq!(pixel(&png, at), (POCHE.0, POCHE.1, POCHE.2));
    }

    #[test]
    fn plans_draw_what_their_view_range_sees() {
        let mut s = house();
        // A low wall across the room (11), 900 mm tall; a floor (12); the roof over it all (13).
        s.script("wall {\"points\": [[1000, 4500], [5000, 4500]], \"height\": 900}\nfloor {}\nroof {}").unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        // Cut at 1200: the window (900 to 2400 up) is open, and the low wall below the cut is seen from
        // above, its outline thin and no poché.
        assert_eq!(pixel(&png, d.view.px(P2(8050.0, 3000.0))), (255, 255, 255), "the window's opening");
        assert_eq!(d.pick(d.view.px(P2(3000.0, 4600.0)), 2.0), Some(100010));
        assert_eq!(pixel(&png, d.view.px(P2(3000.0, 4500.0))), (255, 255, 255));
        assert!(d.owners.contains(&Some(100012)), "the roof overhead, under the level above");
        // Cut above the window's head, the wall runs solid past it; with the top under the roof's
        // eaves, the roof isn't seen.
        s.execute("modify", &serde_json::json!({"id": 100000, "view_range": {"cut": 2500, "top": 2600}})).unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        assert_eq!(pixel(&png_of(&d), d.view.px(P2(8000.0, 3000.0))), (POCHE.0, POCHE.1, POCHE.2));
        assert!(!d.owners.contains(&Some(100012)));
        // From Level 2, the floor below shows once the view depth reaches down to it.
        assert!(!plan(&s.model, 100001, 800, 600).owners.contains(&Some(100011)));
        s.execute("modify", &serde_json::json!({"id": 100001, "view_range": {"depth": -3000}})).unwrap();
        assert!(plan(&s.model, 100001, 800, 600).owners.contains(&Some(100011)));
    }

    fn png_of(d: &Drawing) -> Vec<u8> {
        png(d).unwrap()
    }

    #[test]
    fn crop_regions_clip_plans_and_sections() {
        let mut s = house();
        s.execute("crop", &serde_json::json!({"view": 100000, "region": [[-1000, -1000], [4000, 4000]]})).unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        assert!((d.view.cx - 1500.0).abs() < 1.0 && (d.view.cy - 1500.0).abs() < 1.0, "fitted to the crop: {:?}", d.view);
        assert!(!d.owners.contains(&Some(100003)), "the east wall lies outside");
        assert_eq!(d.pick(d.view.px(P2(3000.0, 0.0)), 2.0), Some(100002), "the south wall, up to the crop's edge");
        assert_eq!(d.pick(d.view.px(P2(5000.0, 0.0)), 2.0), None);
        // Annotation is whole or not there: the room's tag, its point on the crop's edge, keeps its name whole.
        assert!(d.owners.contains(&Some(100008)));
        let name = d.view.px(P2(4000.0 + 300.0, 3000.0));
        assert!(d.pick((name.0, name.1 - 16.0 * d.k), 3.0) == Some(100008), "the name past the crop's edge");
        // Grid 1 stops at the crop's edge, its bubble there.
        let (x, y) = d.view.px(P2(0.0, 4000.0));
        let r = bubble(&d, 100009) / 2.0;
        assert_eq!(d.pick((x + r, y - r), 2.0), Some(100009));
        // A section cropped to the ground floor's lower part: Level 2 isn't in it, and the cut wall stops.
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}").unwrap();
        s.execute("crop", &serde_json::json!({"view": 100010, "region": [[0, -100], [5000, 2000]]})).unwrap();
        let view = section_fit(&s.model, 100010, 800, 600);
        let d = section(&s.model, 100010, view);
        assert!(!d.owners.contains(&Some(100001)) && d.owners.contains(&Some(100000)), "only the levels inside");
        let png = section_png(&s.model, 100010, view).unwrap();
        // (Beside grid 1, on the wall's centre line.)
        assert_eq!(pixel(&png, view.px(P2(950.0, 1500.0))), (POCHE.0, POCHE.1, POCHE.2), "the west wall, cut");
        assert_eq!(pixel(&png, view.px(P2(950.0, 2500.0))), (255, 255, 255), "above the crop");
    }

    #[test]
    fn notes_spot_elevations_and_dimensions_draw_in_their_views() {
        let mut s = house();
        // A note (11), a floor (12) and a spot elevation on it (13); a slanted wall (14) and an angular
        // dimension (15) between it and the south wall; a round column (16) and a radial dimension (17).
        s.script(
            r#"text {"text": "NOTE", "at": [1000, 5000]}
               floor {}
               spot {"at": [2000, 2000]}
               wall {"points": [[0, 0], [3000, 3000]], "type": "Interior - 100mm"}
               dimension {"kind": "angular", "refs": [[4000, 0], [1500, 1500]], "at": [2500, 1000]}
               column {"at": [6000, 4000], "type": "Round 300"}
               dimension {"kind": "radial", "refs": [[6150, 4000]], "at": [6800, 4800]}"#,
        )
        .unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        let dark = |at: (f32, f32)| {
            let (r, g, b) = pixel(&png, at);
            r < 200 && g < 200 && b < 200
        };
        // The note: its first letter's upright, just right of and below its top left corner.
        let (x, y) = d.view.px(P2(1000.0, 5000.0));
        assert_eq!(d.pick((x + 1.0, y + 6.0), 2.0), Some(100010));
        // The spot elevation's mark: a triangle standing on the point.
        let (x, y) = d.view.px(P2(2000.0, 2000.0));
        assert!(dark((x, y - 4.0)), "its triangle");
        assert_eq!(d.pick((x, y - 3.0), 2.0), Some(100012));
        // The angular dimension's arc, 1000 mm out from the corner at 45° / 2 round from east.
        let r = P2(2500.0, 1000.0).length();
        let mid = P2(22.5f64.to_radians().cos(), 22.5f64.to_radians().sin()) * r;
        assert_eq!(d.pick(d.view.px(mid), 2.0), Some(100014));
        // The radial one's line, from the column's centre toward `at`.
        let along = P2(6000.0, 4000.0) + (P2(6800.0, 4800.0) - P2(6000.0, 4000.0)) * 0.5;
        assert_eq!(d.pick(d.view.px(along), 2.0), Some(100016));
        // In a section: a spot elevation at its point, and a note.
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}\nspot {\"at\": [3000, 2000], \"view\": 100017}\ntext {\"text\": \"N\", \"at\": [5000, 2500], \"view\": 100017}").unwrap();
        let view = section_fit(&s.model, 100017, 800, 600);
        let d = section(&s.model, 100017, view);
        let (x, y) = view.px(P2(3000.0, 2000.0));
        assert_eq!(d.pick((x, y - 3.0), 2.0), Some(100018));
        assert!(d.owners.contains(&Some(100019)));
    }

    #[test]
    fn a_spot_coordinate_draws_a_cross_and_its_north_over_its_east() {
        let mut s = house();
        s.script(r#"spot_coordinate {"at": [2000, 2000]}"#).unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        let (x, y) = d.view.px(P2(2000.0, 2000.0));
        let (r, g, b) = pixel(&png, (x + 3.0, y));
        assert!(r < 200 && g < 200 && b < 200, "its cross");
        assert_eq!(d.pick((x + 3.0, y), 2.0), Some(100010));
    }

    #[test]
    fn spot_elevations_read_signed_heights_in_the_project_units() {
        let text = |units, z| {
            crate::elevation_types::ElevationFormat { units: Some(units), decimals: None }.text(
                z,
                units,
                None,
                &crate::dims::Signs::default(),
            )
        };
        assert_eq!(
            [text(Units::Millimetres, 0.3), text(Units::Millimetres, 3000.0), text(Units::Millimetres, -600.0)],
            ["±0", "+3000", "-600"]
        );
        assert_eq!([text(Units::Metres, 0.0), text(Units::FeetInches, 3000.0)], ["±0.00", "+9'-10 1/8\""]);
    }

    #[test]
    fn plans_show_slope_arrows_and_shafts_and_the_holes_they_cut() {
        let mut s = house();
        // A ramp (11) rising east; an upper floor (12); a shaft (13) from Level 1 up through it.
        s.script(
            r#"floor {"boundary": [[1000, 500], [7000, 500], [7000, 2000], [1000, 2000]], "slope": 5, "arrow": [[1000, 1250], [7000, 1250]]}
               floor {"level": 100001, "boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]]}
               shaft {"boundary": [[3000, 3000], [4000, 3000], [4000, 5000], [3000, 5000]]}"#,
        )
        .unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let ramp: Vec<&Prim> = d.prims.iter().zip(&d.owners).filter(|(_, o)| **o == Some(100010)).map(|(p, _)| p).collect();
        assert!(ramp.iter().any(|p| matches!(p, Prim::Fill { color, .. } if *color == INK)), "its slope arrow's head");
        // Cut by Level 1's plan, the shaft shows its outline and a cross; from Level 2, the hole in its floor.
        assert_eq!(d.pick(d.view.px(P2(3500.0, 4000.0)), 2.0), Some(100012), "where its cross crosses");
        let up = plan(&s.model, 100001, 800, 600);
        assert!(!up.owners.contains(&Some(100012)));
        assert_eq!(up.pick(up.view.px(P2(3500.0, 3000.0)), 2.0), Some(100011), "the hole's edge");
    }

    #[test]
    fn ceiling_plans_look_up_at_ceilings_over_walls_cut_above_the_doors() {
        let mut s = house();
        // A tiled ceiling (11) in the room, its grid through its middle: 600 mm squares from (4000, 3000).
        s.script(r#"ceiling {"point": [4000, 1500], "type": "Tile 600 x 600"}"#).unwrap();
        let d = ceiling_plan(&s.model, 100000, 800, 600);
        let png = png(&d).unwrap();
        assert_eq!(pixel(&png, d.view.px(P2(2000.0, 0.0))), (POCHE.0, POCHE.1, POCHE.2), "cut at 2300 mm, over the door");
        assert_eq!(pixel(&png, d.view.px(P2(8050.0, 3000.0))), (255, 255, 255), "the window's opening, cut");
        let (r, g, b) = pixel(&png, d.view.px(P2(4000.0, 1500.0)));
        assert!(r < 200 && g < 200 && b < 200, "a grid line: {:?}", (r, g, b));
        assert_eq!(d.pick(d.view.px(P2(4300.0, 1500.0)), 2.0), None, "the middle of a tile");
        assert!(d.owners.contains(&Some(100010)) && !d.owners.contains(&Some(100008)), "the ceiling; no room tag");
        assert!(!plan(&s.model, 100000, 800, 600).owners.contains(&Some(100010)), "a floor plan looks down");
        // A section cuts it.
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}").unwrap();
        let view = section_fit(&s.model, 100011, 800, 600);
        assert_eq!(section(&s.model, 100011, view).pick(view.px(P2(5000.0, 2610.0)), 2.0), Some(100010));
    }

    #[test]
    fn ceiling_plans_see_the_beams_over_their_cut_up_to_the_ceiling() {
        let mut s = house();
        // A ceiling at 2600 mm. Beams: one hanging below it, its bottom at 2450; one over it, its bottom at 2700; one
        // outside the room, over no ceiling, its bottom at 2700 too.
        s.script(
            r#"ceiling {"point": [4000, 1500]}
               beam {"points": [[1000, 1500], [7000, 1500]], "offset": 2450, "justify": "bottom"}
               beam {"points": [[1000, 4500], [7000, 4500]], "offset": 2700, "justify": "bottom"}
               beam {"points": [[9000, 0], [9000, 6000]], "offset": 2700, "justify": "bottom"}"#,
        )
        .unwrap();
        let beams: Vec<u64> = s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Beam(_))).map(|(id, _)| *id).collect();
        let [under, over, outside] = beams[..] else { panic!("{beams:?}") };
        let d = ceiling_plan(&s.model, 100000, 800, 600);
        assert!(d.owners.contains(&Some(under)), "seen below the ceiling, in projection");
        assert!(!d.owners.contains(&Some(over)), "hidden by the ceiling under it");
        assert!(d.owners.contains(&Some(outside)), "over no ceiling, seen");
        // Its outline, not its centre line: an edge picks it, its middle doesn't.
        let half = s.model.elements.iter().find_map(|(id, e)| match e {
            Element::Beam(_) => stands(&s.model, *id, e, None).map(|(o, ..)| {
                let ys = o.iter().map(|p| p.1);
                (ys.clone().fold(f64::NEG_INFINITY, f64::max) - ys.fold(f64::INFINITY, f64::min)) / 2.0
            }),
            _ => None,
        });
        let half = half.unwrap();
        assert_eq!(d.pick(d.view.px(P2(4000.0, 1500.0 + half)), 2.0), Some(under));
    }

    #[test]
    fn a_ceiling_at_the_top_of_the_view_range_hides_a_beam_lying_on_it() {
        // The view range's top is held: a ceiling there is seen, and a beam whose bottom is there too, over it, is hidden.
        let mut s = house();
        let top = s.model.plan_range(100000u64).top - s.model.elevation(s.model.guid(100000u64));
        s.script(&format!(r#"beam {{"points": [[1000, 1500], [7000, 1500]], "offset": {top}, "justify": "bottom"}}"#)).unwrap();
        let beam = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Beam(_))).map(|(id, _)| *id);
        assert!(ceiling_plan(&s.model, 100000, 800, 600).owners.contains(&beam), "seen, at the top, {top} mm");
        s.script(&format!(r#"ceiling {{"point": [4000, 1500], "offset": {top}}}"#)).unwrap();
        let d = ceiling_plan(&s.model, 100000, 800, 600);
        assert!(!d.owners.contains(&beam), "hidden by the ceiling at the top, {top} mm");
    }

    #[test]
    fn plans_draw_stairs_that_turn_ramps_and_railings() {
        let mut s = house();
        // A stair (11) turning right at a landing and its railings (12, 13); a ramp (14) turning back
        // at a landing; a railing (15) along a path.
        s.script(
            r#"stair {"start": [1000, 1000], "angle": 90, "landings": [{"at": 8, "turn": -90}]}
               railing {"host": 100010}
               ramp {"start": [-6000, -3000], "angle": 0, "height": 600, "landings": [{"at": 300, "turn": 180}]}
               railing {"path": [[0, 7000], [4000, 7000]]}"#,
        )
        .unwrap();
        let d = plan(&s.model, 100000, 800, 600);
        let at = |x, y| d.view.px(P2(x, y));
        assert_eq!(d.pick(at(2340.0, 3200.0), 2.0), Some(100010), "a riser of the run past the landing");
        assert_eq!(d.pick(at(550.0, 2000.0), 1.0), Some(100011), "the left railing, in from the stair's edge");
        assert_eq!(d.pick(at(-4200.0, -3600.0), 2.0), Some(100013), "the ramp's edge");
        assert_eq!(d.pick(at(2000.0, 7000.0), 2.0), Some(100014));
        let drawn = |d: &Drawing, id, f: &dyn Fn(&Prim) -> bool| d.prims.iter().zip(&d.owners).any(|(p, o)| *o == Some(id) && f(p));
        let arrow = |p: &Prim| matches!(p, Prim::Fill { color, .. } if *color == INK);
        assert!(drawn(&d, 100010, &arrow) && drawn(&d, 100013, &arrow), "walk lines ending in arrows");
        assert!(drawn(&d, 100010, &|p| matches!(p, Prim::Line { dash: Some(_), .. })), "above the cut plane, dashed");
        let up = plan(&s.model, 100001, 800, 600);
        assert!(up.owners.contains(&Some(100010)) && !up.owners.contains(&Some(100013)), "from above: the stair, not the ramp");
    }

    #[test]
    fn the_plan_of_a_level_a_stair_passes_shows_it_going_up_and_coming_from_below() {
        let mut s = house();
        s.script(
            r#"level {"name": "Level 3", "elevation": 6000}
               stair {"start": [20000, 0], "angle": 90, "width": 1200, "top_level": "Level 3", "multistorey": true}"#,
        )
        .unwrap();
        let id = *s.model.elements.iter().find(|(_, e)| matches!(e, Element::Stair(_))).unwrap().0;
        let levels: Vec<Id> = s.model.levels().into_iter().map(|(id, _)| id).collect();
        let of = |level: Id| {
            let d = plan(&s.model, level, 800, 600);
            let mine: Vec<Prim> = d.prims.iter().zip(&d.owners).filter(|(_, o)| **o == Some(id)).map(|(p, _)| p.clone()).collect();
            let arrows = mine.iter().filter(|p| matches!(p, Prim::Fill { color, .. } if *color == INK)).count();
            let dashed = mine.iter().any(|p| matches!(p, Prim::Line { dash: Some(_), .. }));
            // The stair is in the picture: its far end, 4480 north of its foot.
            let (x, y) = d.view.px(P2(20000.0, 4400.0));
            (arrows, dashed, (0.0..800.0).contains(&x) && (0.0..600.0).contains(&y))
        };
        // Where it starts: up, the rest dashed over the cut. Where it passes: up to the break mark and down from past it,
        // nothing dashed, the storey below seen there. Where it ends: down alone.
        assert_eq!(of(levels[0]), (1, true, true));
        assert_eq!(of(levels[1]), (2, false, true));
        assert_eq!(of(levels[2]), (1, false, true));
    }

    #[test]
    fn svg_and_png_are_well_formed() {
        let s = house();
        let d = plan(&s.model, 100000, 640, 480);
        let svg = svg(&d);
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"), "{svg}");
        assert_eq!(svg.matches("<path").count(), d.prims.len());
        let pm = tiny_skia::Pixmap::decode_png(&png(&d).unwrap()).unwrap();
        assert_eq!((pm.width(), pm.height()), (640, 480));
    }

    /// How tall the lettering element `id` draws is, px: its tallest stroke.
    fn lettering(d: &Drawing, id: Id) -> f32 {
        (d.prims.iter().zip(&d.owners).zip(&d.parts))
            .filter(|((_, o), p)| **o == Some(id) && **p == Part::Text)
            .filter_map(|((prim, _), _)| match prim {
                Prim::Line { pts, .. } => {
                    Some(pts.iter().map(|p| p.1).fold(f32::MIN, f32::max) - pts.iter().map(|p| p.1).fold(f32::MAX, f32::min))
                }
                Prim::Fill { rings, .. } => {
                    let ys: Vec<f32> = rings.iter().flatten().map(|p| p.1).collect();
                    (!ys.is_empty()).then(|| ys.iter().copied().fold(f32::MIN, f32::max) - ys.iter().copied().fold(f32::MAX, f32::min))
                }
                _ => None,
            })
            .fold(0.0, f32::max)
    }

    /// Eight by six metres of walls built of layers, with a door (7) and a window (8).
    fn layered_house() -> Session {
        let mut s = Session::new();
        s.script(
            r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true, "type": "Exterior - 300mm"}
               door {"at": [2000, 0]}
               window {"at": [8000, 3000]}"#,
        )
        .unwrap();
        s
    }

    /// How wide the bubble element `id` draws is (its widest closed line), px.
    fn bubble(d: &Drawing, id: Id) -> f32 {
        (d.prims.iter().zip(&d.owners))
            .filter(|(_, o)| **o == Some(id))
            .filter_map(|(prim, _)| match prim {
                Prim::Line { pts, closed: true, .. } => {
                    Some(pts.iter().map(|p| p.0).fold(f32::MIN, f32::max) - pts.iter().map(|p| p.0).fold(f32::MAX, f32::min))
                }
                _ => None,
            })
            .fold(0.0, f32::max)
    }

    /// How far, px, the middle of the bubble element `id` draws is from the nearer of the line's `ends`.
    fn bubble_gap(d: &Drawing, id: Id, ends: [(f32, f32); 2]) -> f32 {
        (d.prims.iter().zip(&d.owners))
            .filter(|(_, o)| **o == Some(id))
            .filter_map(|(prim, _)| match prim {
                Prim::Line { pts, closed: true, .. } => {
                    let n = pts.len() as f32;
                    Some((pts.iter().map(|p| p.0).sum::<f32>() / n, pts.iter().map(|p| p.1).sum::<f32>() / n))
                }
                _ => None,
            })
            .flat_map(|c| ends.map(|e| (c.0 - e.0).hypot(c.1 - e.1)))
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_views_scale_sizes_its_annotation_as_paper_at_that_scale_holds_it() {
        let mut s = house();
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 50})).unwrap();
        // A tenth of a pixel to the mm: at 1 : 50, annotation is paper size (2.5 mm lettering at DENSITY px to the mm).
        let view = View { angle: 0.0, scale: 0.1, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 };
        let grid = |s: &Session, view: View| {
            let d = draw(&s.model, 100000, view);
            (lettering(&d, 100009), bubble(&d, 100009))
        };
        let (text, ring) = grid(&s, view);
        assert!((8.0..=18.0).contains(&text) && (ring - 31.25).abs() < 2.0, "{text} {ring}");
        // The bubble stands where it did, its middle a bubble's radius, times k, past the grid's end.
        let ends = [view.px(P2(0.0, -2000.0)), view.px(P2(0.0, 8000.0))];
        assert!((bubble_gap(&draw(&s.model, 100000, view), 100009, ends) - ring / 2.0).abs() < 0.5);
        for (n, k) in [(50, 1.0), (100, 2.0), (200, 4.0), (25, 0.5)] {
            s.execute("scale", &serde_json::json!({"view": 100000, "scale": n})).unwrap();
            let (t, r) = grid(&s, view);
            assert!((t - text * k).abs() < 1.0 && (r - ring * k).abs() < 1.0, "1 : {n}: {t} {r}");
            let gap = bubble_gap(&draw(&s.model, 100000, view), 100009, ends);
            assert!((gap - ring / 2.0 * k).abs() < 0.5, "1 : {n}: the bubble grows about the grid's end: {gap}");
        }
        // Zoomed in twice, the same view's annotation is twice the size: a screen showing 1 mm as 0.2 px, at 1 : 100.
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 100})).unwrap();
        let (t, _) = grid(&s, View { scale: 0.2, ..view });
        assert!((t - text * 4.0).abs() < 2.0, "{t}");
    }

    #[test]
    fn a_sections_scale_sizes_its_annotation_and_a_sheet_keeps_paper_size() {
        let mut s = house();
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}").unwrap();
        // The section's own line, from its start, and up.
        let view = View { angle: 0.0, scale: 0.1, cx: 5000.0, cy: 1500.0, width: 1200, height: 800 };
        s.execute("scale", &serde_json::json!({"view": 100010, "scale": 50})).unwrap();
        let none = lettering(&section(&s.model, 100010, view), 100009);
        assert!((8.0..=18.0).contains(&none), "{none}");
        s.execute("scale", &serde_json::json!({"view": 100010, "scale": 100})).unwrap();
        let hundred = lettering(&section(&s.model, 100010, view), 100009);
        assert!((hundred - 2.0 * none).abs() < 1.0, "{hundred}");
        // On paper, at the viewport's scale, annotation is paper size whatever the view's own says.
        s.script("sheet {\"name\": \"Plans\"}\nplace {\"sheet\": \"A101\", \"view\": 100000, \"scale\": 100}").unwrap();
        // The sheet is 12, its viewport 13.
        let before = png(&crate::sheet::draw(&s.model, 100011).unwrap()).unwrap();
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 20})).unwrap();
        assert_eq!(png(&crate::sheet::draw(&s.model, 100011).unwrap()).unwrap(), before);
    }

    /// How many of the hatching lines (thin), then of the lines between layers, element `id` draws.
    fn layer_detail(d: &Drawing, id: Id) -> (usize, usize) {
        let lines = |wide: bool| {
            (d.prims.iter().zip(&d.owners).zip(&d.parts))
                .filter(|((prim, o), p)| {
                    **o == Some(id)
                        && **p == Part::Pattern
                        && matches!(prim, Prim::Line { width, .. } if (*width >= d.width(Pen::PROJECTION) - 1e-4) == wide)
                })
                .count()
        };
        (lines(false), lines(true))
    }

    /// How many primitives element `id` draws.
    fn drawn_by(d: &Drawing, id: Id) -> usize {
        d.owners.iter().filter(|o| **o == Some(id)).count()
    }

    #[test]
    fn a_plans_detail_level_takes_patterns_then_layers_then_symbols_away() {
        let mut s = layered_house();
        s.script(
            r#"type {"category": "floor", "name": "Tiled", "layers": [{"material": "Ceramic tile", "thickness": 20}, {"material": "Concrete", "thickness": 180}]}
               floor {"type": "Tiled"}"#,
        )
        .unwrap();
        // Walls 3 to 6, the door 7, the window 8, the floor 9; layers 100 mm wide are 20 px, wide enough for their patterns.
        let view = View { angle: 0.0, scale: 0.2, cx: 4000.0, cy: 3000.0, width: 2000, height: 1400 };
        let all = |s: &Session| {
            let d = draw(&s.model, 100000, view);
            (layer_detail(&d, 100002), drawn_by(&d, 100006), drawn_by(&d, 100007), layer_detail(&d, 100008).0)
        };
        let (fine, fine_door, fine_window, fine_floor) = all(&s);
        assert!(fine.0 > 0 && fine.1 > 0 && fine_floor > 0, "{fine:?} {fine_floor}: its patterns, and the lines between layers");
        s.execute("detail", &serde_json::json!({"view": 100000, "detail": "medium"})).unwrap();
        // The layers stay, the patterns go.
        assert_eq!(all(&s), ((0, fine.1), fine_door, fine_window, 0));
        s.execute("detail", &serde_json::json!({"view": 100000, "detail": "coarse"})).unwrap();
        let (coarse, door, window, floor) = all(&s);
        assert_eq!((coarse, floor), ((0, 0), 0), "one poché");
        assert!(door < fine_door && window < fine_window, "an opening is its gap and jambs: {door} {window}");
        assert!(door >= 3 && window >= 3, "which are still there");
        // The ceiling plan is the same level's.
        assert!(drawn_by(&ceiling_plan(&s.model, 100000, 800, 600), 100002) > 0);
    }

    /// The extremes of what `d` draws, px: left, top, right, bottom.
    fn drawn_extent(d: &Drawing) -> [f32; 4] {
        let mut e = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let pts = d.paint_prims().flat_map(|(_, p)| match p {
            Prim::Fill { rings, .. } => rings.iter().flatten().copied().collect::<Vec<_>>(),
            Prim::Line { pts, .. } => pts.clone(),
            Prim::Image { .. } | Prim::Text { .. } => Vec::new(),
        });
        for (x, y) in pts {
            e = [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)];
        }
        e
    }

    #[test]
    fn a_big_scale_leaves_room_round_a_view_for_the_annotation_it_makes_big() {
        let mut s = house();
        // The section is 11, the elevation 12.
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}\nelevation {\"facing\": \"south\"}").unwrap();
        let (w, h) = (1000, 800);
        let mut reached = Vec::new();
        for n in [10, 20, 100, 500, 5000] {
            for view in [100000, 100010, 100011] {
                s.execute("scale", &serde_json::json!({"view": view, "scale": n})).unwrap();
            }
            let (flat, ceiling) = (plan(&s.model, 100000, w, h), ceiling_plan(&s.model, 100000, w, h));
            let cut = |id| section(&s.model, id, section_fit(&s.model, id, w, h));
            for (what, d) in [("plan", flat), ("ceiling plan", ceiling), ("section", cut(11)), ("elevation", cut(12))] {
                let [l, t, r, b] = drawn_extent(&d);
                assert!(l >= 0.0 && t >= 0.0 && r <= w as f32 && b <= h as f32, "1 : {n}, {what}: {l} {t} {r} {b} in {w} x {h}");
                if what == "plan" {
                    reached.push((n, d.view.scale));
                }
            }
        }
        // The room is the annotation's, no more: a plan at 1 : 20 is as large as one at 1 : 10, whose annotation is smaller
        // than the least room, and at 1 : 500 not so small that the drawing is a dot.
        let at = |n| reached.iter().find(|(k, _)| *k == n).map(|(_, s)| *s).unwrap();
        assert_eq!(at(20), at(10));
        assert!(at(500) > at(10) / 4.0 && at(500) < at(10), "{reached:?}");
    }

    #[test]
    fn a_tools_sketch_of_annotation_is_the_size_its_view_would_draw_it() {
        let mut s = house();
        let view = View { angle: 0.0, scale: 0.1, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 };
        let spot = Element::Spot(crate::model::Spot::new(s.model.guid(100000), P2(4000.0, 3000.0)));
        let text = |s: &Session| lettering(&sketch(&s.model, view, 99, &spot), 99);
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 50})).unwrap();
        let none = text(&s);
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 100})).unwrap();
        assert!((text(&s) - 2.0 * none).abs() < 1.0, "{none} {}", text(&s));
    }

    #[test]
    fn a_sections_detail_level_takes_the_same_away_of_what_it_cuts() {
        let mut s = layered_house();
        s.script("section {\"start\": [-1000, 3000], \"end\": [9000, 3000]}").unwrap();
        // The section is 9.
        let view = section_fit(&s.model, 100008, 1600, 1000);
        // Walls 6 and 4 are cut, west and east.
        let all = |s: &Session| layer_detail(&section(&s.model, 100008, view), 100005);
        let fine = all(&s);
        assert!(fine.0 > 0 && fine.1 > 0, "{fine:?}");
        s.execute("detail", &serde_json::json!({"view": "Section 1", "detail": "medium"})).unwrap();
        assert_eq!(all(&s), (0, fine.1));
        s.execute("detail", &serde_json::json!({"view": 100008, "detail": "coarse"})).unwrap();
        assert_eq!(all(&s), (0, 0));
    }

    /// The widest line wall `id` draws through `view`, px.
    fn widest(s: &Session, view: View, id: Id) -> f32 {
        let d = draw(&s.model, 100000, view);
        (d.prims.iter().zip(&d.owners))
            .filter_map(|(p, o)| match p {
                Prim::Line { width, .. } if *o == Some(id) => Some(*width),
                _ => None,
            })
            .fold(0.0, f32::max)
    }

    fn first_wall(s: &Session) -> Id {
        s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).unwrap()
    }

    #[test]
    fn a_line_is_its_pens_width_on_the_paper_its_view_stands_for() {
        let mut s = house();
        let wall = first_wall(&s);
        // A tenth of a pixel to the mm at 1 : 50 is 5 px to a mm of paper: a cut wall's outline, pen 10, is as wide as the
        // project's line weights say at 1 : 50.
        let view = View { angle: 0.0, scale: 0.1, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 };
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 50})).unwrap();
        let at_50 = widest(&s, view, wall);
        let mm = s.model.line_weights().at(50.0).mm(Pen::CUT, false) as f32;
        assert!((at_50 - mm * 5.0).abs() < 1e-4, "{at_50}");
        // At 1 : 100 the same screen stands for half the paper, so the pen is twice the pixels; zoomed in twice, twice again.
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 100})).unwrap();
        assert!((widest(&s, view, wall) - 3.5).abs() < 1e-4, "pen 10, 0.35 mm: {}", widest(&s, view, wall));
        assert!((widest(&s, View { scale: 0.2, ..view }, wall) - 7.0).abs() < 1e-4);
        // However far in or out: a pixel to the mm is 20 times the paper (35 px), a 500th of one a 25th (0.07 px).
        assert!((widest(&s, View { scale: 1.0, ..view }, wall) - 35.0).abs() < 1e-3, "{}", widest(&s, View { scale: 1.0, ..view }, wall));
        assert!((widest(&s, View { scale: 0.002, ..view }, wall) - 0.07).abs() < 1e-5);
        // A weight overridden is a pen too.
        s.execute("graphics", &serde_json::json!({"view": 100000, "categories": {"walls": {"cut": {"weight": 13}}}})).unwrap();
        assert!((widest(&s, view, wall) - 0.7 * 5.0 * 2.0).abs() < 1e-4, "pen 13, 0.7 mm: {}", widest(&s, view, wall));
    }

    #[test]
    fn walls_of_one_material_share_one_hatch_laid_from_the_origin_whichever_way_they_run() {
        // A rectangle of hatched walls, each running its own way round: the hatch is the material's, not the wall's, so
        // every wall's lines run the same way and lie on the same lattice from the project's origin.
        let mut s = Session::new();
        s.script(
            r#"material {"name": "Hatched", "cut": "diagonal"}
               type {"category": "wall", "name": "Hatched Wall", "layers": [{"material": "Hatched", "thickness": 300}]}
               wall {"points": [[0, 0], [6000, 0], [6000, 4000], [0, 4000]], "closed": true, "type": "Hatched Wall"}"#,
        )
        .unwrap();
        let walls: Vec<Id> = s.model.elements.iter().filter_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).collect();
        assert_eq!(walls.len(), 4);
        let level = s.model.levels()[0].0;
        let view = View { angle: 0.0, scale: 0.1, cx: 3000.0, cy: 2000.0, width: 900, height: 700 };
        let d = draw(&s.model, level, view);
        let mut ways = Vec::new();
        let mut lattice = Vec::new();
        for ((p, o), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
            let (Prim::Line { pts, .. }, Some(o), Part::Pattern) = (p, o, part) else { continue };
            if !walls.contains(o) || pts.len() != 2 {
                continue;
            }
            let (a, b) = (P2(f64::from(pts[0].0), f64::from(pts[0].1)), P2(f64::from(pts[1].0), f64::from(pts[1].1)));
            if a.dist(b) < 4.0 {
                continue;
            }
            let u = (b - a).unit();
            let u = if u.0 < 0.0 { u * -1.0 } else { u };
            ways.push((*o, u));
            // How far across the lines each lies: on one lattice, a whole number of steps from any other.
            lattice.push((*o, a.dot(u.perp())));
        }
        for w in &walls {
            assert!(ways.iter().any(|(o, _)| o == w), "wall {w} is hatched");
        }
        let (_, first) = ways[0];
        for (o, u) in &ways {
            assert!(u.dist(first) < 0.02, "wall {o}'s hatch runs {u:?}, another's {first:?}");
        }
        let gaps: Vec<f64> = lattice.iter().map(|(_, c)| *c).collect();
        let step = gaps.windows(2).map(|w| (w[1] - w[0]).abs()).filter(|g| *g > 1.0).fold(f64::INFINITY, f64::min);
        assert!(step.is_finite());
        for c in &gaps {
            let k = (c - gaps[0]) / step;
            assert!((k - k.round()).abs() < 0.05, "a line {k} steps off the others' lattice");
        }
    }

    #[test]
    fn cut_hatches_and_dashes_are_on_the_paper_and_zoom_with_it() {
        let mut s = Session::new();
        s.script(
            r#"material {"name": "Hatched", "cut": "diagonal"}
               type {"category": "wall", "name": "Hatched Wall", "layers": [{"material": "Hatched", "thickness": 500}]}
               wall {"points": [[0, 0], [4000, 0]], "type": "Hatched Wall"}
               beam {"points": [[0, 2000], [4000, 2000]], "offset": 300, "justify": "bottom"}"#,
        )
        .unwrap();
        let wall = s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).unwrap();
        let beam = s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Beam(_)).then_some(*id)).unwrap();
        let level = s.model.levels()[0].0;
        let at = |m: &Model, zoom: f64| draw(m, level, View { angle: 0.0, scale: zoom, cx: 2000.0, cy: 1000.0, width: 2000, height: 1600 });
        let hatch = |d: &Drawing| {
            (d.prims.iter().zip(&d.owners).zip(&d.parts))
                .filter(|((p, o), part)| **o == Some(wall) && **part == Part::Pattern && matches!(p, Prim::Line { .. }))
                .count()
        };
        let dash = |d: &Drawing| {
            (d.prims.iter().zip(&d.owners)).find_map(|(p, o)| match p {
                Prim::Line { dash: Some(dash), .. } if *o == Some(beam) => Some(dash.clone()),
                _ => None,
            })
        };
        let (near, far) = (at(&s.model, 0.2), at(&s.model, 0.1));
        // The paper zooms: as many hatch lines across the wall however near, each dash twice as long twice as near.
        assert!(hatch(&far) > 0);
        assert_eq!(hatch(&near), hatch(&far));
        let (dn, df) = (dash(&near).unwrap(), dash(&far).unwrap());
        assert!(dn.iter().zip(&df).all(|(n, f)| (n - 2.0 * f).abs() < 1e-3), "{dn:?} {df:?}");
        // An override's dash too.
        s.execute("graphics", &serde_json::json!({"view": level, "elements": {beam.to_string(): {"projection": {"dash": "dotted"}}}}))
            .unwrap();
        let (dn, df) = (dash(&at(&s.model, 0.2)).unwrap(), dash(&at(&s.model, 0.1)).unwrap());
        assert!(dn.iter().zip(&df).all(|(n, f)| (n - 2.0 * f).abs() < 1e-3), "{dn:?} {df:?}");
    }

    #[test]
    fn pen_0_is_a_hairline_at_any_scale_and_zoom_and_still_prints() {
        let mut s = house();
        let wall = first_wall(&s);
        s.execute("graphics", &serde_json::json!({"view": 100000, "categories": {"walls": {"cut": {"weight": 0}}}})).unwrap();
        for (n, zoom) in [(50, 0.1), (200, 0.1), (100, 0.5)] {
            s.execute("scale", &serde_json::json!({"view": 100000, "scale": n})).unwrap();
            let view = View { angle: 0.0, scale: zoom, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 };
            assert_eq!(widest(&s, view, wall), 0.0, "1 : {n} at {zoom}");
        }
        // Width 0 is the thinnest line the device draws: the PNG draws it, the SVG a pixel that zooming doesn't widen, the
        // PDF its own hairline (`0 w`).
        let view = View { angle: 0.0, scale: 0.1, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 };
        let d = draw(&s.model, 100000, view);
        let img = tiny_skia::Pixmap::decode_png(&png(&d).unwrap()).unwrap();
        // The north wall, 200 mm thick on its axis: its outside face.
        let (x, y) = view.px(P2(5000.0, 6100.0));
        let dark = (y as u32 - 3..y as u32 + 3).filter_map(|y| img.pixel(x as u32, y)).filter(|c| c.red() < 128).count();
        assert!(dark >= 1, "the wall's outside face is drawn");
        assert!(svg(&d).contains(r#"stroke-width="1" vector-effect="non-scaling-stroke""#));
        assert!(crate::pdf::contents(&d, P2(200.0, 160.0)).0.contains(" 0 w "));
    }

    #[test]
    fn a_view_always_has_a_scale_and_one_without_its_own_is_at_1_100() {
        let mut s = house();
        let view = View { angle: 0.0, scale: 0.1, cx: 4000.0, cy: 3000.0, width: 1000, height: 800 };
        let none = png(&draw(&s.model, 100000, view)).unwrap();
        assert_eq!(s.execute("scale", &serde_json::json!({"view": 100000})).unwrap()["scale"], 100.0);
        s.execute("scale", &serde_json::json!({"view": 100000, "scale": 100})).unwrap();
        assert_eq!(png(&draw(&s.model, 100000, view)).unwrap(), none);
        let e = s.execute("scale", &serde_json::json!({"view": 100000, "scale": null})).unwrap_err();
        assert!(e.contains("always has a scale"), "{e}");
    }

    #[test]
    fn a_cut_walls_outline_is_inked_over_its_poche_and_not_across_its_joins() {
        let s = house();
        // At 1 : 100 a cut outline (pen 10, 0.35 mm on paper) is 35 mm of the model wide; at a fifth of a pixel to the mm, 7 px.
        let view = View { angle: 0.0, scale: 0.2, cx: 6000.0, cy: 1000.0, width: 1000, height: 800 };
        let d = draw(&s.model, 100000, view);
        let png = png(&d).unwrap();
        // Two pixels inside the south wall's outer face (its axis on y = 0, 200 mm thick): the outline, whole.
        assert_eq!(pixel(&png, view.px(P2(6000.0, -90.0))), (INK.0, INK.1, INK.2), "the outline over the poché");
        assert_eq!(pixel(&png, view.px(P2(6000.0, 90.0))), (INK.0, INK.1, INK.2), "and on its inner face");
        // Where two walls meet at a corner, the mitre between them is poché, no line.
        assert_eq!(pixel(&png, view.px(P2(8000.0, 0.0))), (POCHE.0, POCHE.1, POCHE.2));
        assert_eq!(pixel(&png, view.px(P2(8040.0, 40.0))), (POCHE.0, POCHE.1, POCHE.2));
    }

    #[test]
    fn lettering_turns_its_corners_round_while_a_pens_lines_turn_them_square() {
        let view = View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 400, height: 200 };
        let mut d = Drawing::new(view);
        d.text("VW", (200.0, 100.0), 80.0, INK);
        d.line(&[P2(-150.0, 0.0), P2(-100.0, 50.0), P2(-50.0, 0.0)], Pen::MEDIUM, INK, false);
        let svg = svg(&d);
        let joins: Vec<&str> = svg.split("stroke-linejoin=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
        assert_eq!(joins.last(), Some(&"miter"), "the pen's line");
        assert!(joins.len() > 2 && joins[..joins.len() - 1].iter().all(|j| *j == "round"), "{joins:?}");
        let (pdf, _) = crate::pdf::contents(&d, P2(100.0, 50.0));
        // Round is ` 1 j`; mitred is the PDF's own join, so it is said by saying none.
        let strokes: Vec<&str> = pdf.lines().filter(|l| l.contains(" RG ")).collect();
        assert!(strokes.len() > 2 && strokes[..strokes.len() - 1].iter().all(|l| l.contains(" 1 j ")), "{pdf}");
        assert!(strokes.last().is_some_and(|l| !l.contains(" j ")), "{pdf}");
    }

    #[test]
    fn a_wall_on_its_own_is_inked_all_round_as_one_closed_line_square_at_every_corner() {
        let mut s = Session::new();
        s.script(r#"wall {"points": [[0, 0], [4000, 0]]}"#).unwrap();
        // Half a pixel to the mm: the outline, 35 mm of the model wide at 1 : 100, reaches 17.5 mm past each corner, so 15 mm
        // out each way is ink at a square corner and paper at a round one (21 mm from it).
        let view = View { angle: 0.0, scale: 0.5, cx: 2000.0, cy: 0.0, width: 2400, height: 400 };
        let d = draw(&s.model, 100000, view);
        let cut: Vec<bool> = d
            .prims
            .iter()
            .zip(&d.parts)
            .filter_map(|(p, part)| match p {
                Prim::Line { closed, .. } if *part == Part::Cut => Some(*closed),
                _ => None,
            })
            .collect();
        assert_eq!(cut, [true], "one closed line, no ends");
        let png = png(&d).unwrap();
        for (x, y) in [(-15.0, -115.0), (4015.0, -115.0), (4015.0, 115.0), (-15.0, 115.0)] {
            assert_eq!(pixel(&png, view.px(P2(x, y))), (INK.0, INK.1, INK.2), "the corner by ({x}, {y}), square");
        }
    }

    #[test]
    fn where_two_walls_cut_outlines_meet_at_a_corner_they_join_square_with_no_notch() {
        let s = house();
        // The house's south-east corner: the south wall's axis on y = 0, the east's on x = 8000, both 200 mm thick, so the
        // outer corner is at (8100, -100). The outline, 35 mm of the model wide at 1 : 100, reaches 17.5 mm past it each way,
        // a square corner: 15 mm out each way is inside that square, outside a rounded one (21 mm from the corner, past its
        // 17.5 mm radius). Half a pixel to the mm, to see it.
        let view = View { angle: 0.0, scale: 0.5, cx: 8000.0, cy: 0.0, width: 1000, height: 800 };
        let d = draw(&s.model, 100000, view);
        let png = png(&d).unwrap();
        assert_eq!(pixel(&png, view.px(P2(8115.0, -115.0))), (INK.0, INK.1, INK.2), "the outer corner, square");
        // Each wall's run goes on round the corner into the other's: one line, joined, not two ends meeting.
        let corner = view.px(P2(8100.0, -100.0));
        let through = d.prims.iter().zip(&d.parts).any(|(p, part)| match p {
            Prim::Line { pts, .. } if *part == Part::Cut => {
                pts.len() > 2 && pts[1..pts.len() - 1].iter().any(|q| (q.0 - corner.0).abs() < 0.01 && (q.1 - corner.1).abs() < 0.01)
            }
            _ => false,
        });
        assert!(through, "a run turns the corner");
    }

    /// The text a drawing letters for element `id`: how many strokes of lettering it owns.
    fn lettered_by(d: &Drawing, id: Id) -> usize {
        d.owners.iter().zip(&d.parts).filter(|(o, p)| **o == Some(id) && **p == Part::Text).count()
    }

    /// F4: a reference plane with a name prints it in plan, beyond its end, as Revit's does; one without prints nothing.
    #[test]
    fn a_named_reference_plane_prints_its_name_in_plan() {
        let mut s = house();
        let id = |v: serde_json::Value| v["id"].as_u64().unwrap();
        let named =
            id(s.execute("reference_plane", &serde_json::json!({"name": "Axis", "start": [2000, -1000], "end": [2000, 7000]})).unwrap());
        let bare = id(s.execute("reference_plane", &serde_json::json!({"start": [5000, -1000], "end": [5000, 7000]})).unwrap());
        let level = s.model.levels()[0].0;
        let d = plan(&s.model, level, 800, 600);
        assert!(lettered_by(&d, named) > 0, "its name is lettered");
        assert_eq!(lettered_by(&d, bare), 0, "an unnamed one letters nothing");
        assert!(drawn_by(&d, bare) > 0, "and is still drawn");
    }

    /// The box the lettering element `id` owns in `d` covers, in pixels: `[left, top, right, bottom]`.
    fn lettering_box(d: &Drawing, id: Id) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (prim, _) in d.prims.iter().zip(d.owners.iter().zip(&d.parts)).filter(|(_, (o, p))| **o == Some(id) && **p == Part::Text) {
            if let Prim::Line { pts, .. } = prim {
                for &(x, y) in pts {
                    b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                }
            }
        }
        assert!(b[0] <= b[2], "{id} letters something");
        b
    }

    fn apart(a: [f32; 4], b: [f32; 4]) -> bool {
        a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1]
    }

    /// Two named reference planes 100 mm apart, in plan and in a section across them: their names would lie on each other by
    /// the ends they share, so the second is lettered by its other end, the first where it goes alone.
    #[test]
    fn the_names_of_two_planes_close_together_do_not_overlap() {
        let mut s = house();
        let id = |v: serde_json::Value| v["id"].as_u64().unwrap();
        let mut plane = |name: &str, x: f64| {
            id(s.execute("reference_plane", &serde_json::json!({"name": name, "start": [x, -1000], "end": [x, 7000]})).unwrap())
        };
        let (first, second) = (plane("Center (Left/Right)", 2000.0), plane("Edge", 2100.0));
        let level = s.model.levels()[0].0;
        let d = plan(&s.model, level, 800, 600);
        let (a, b) = (lettering_box(&d, first), lettering_box(&d, second));
        assert!(apart(a, b), "in plan: {a:?} and {b:?}");
        // The first by its end (the top, 7000), the second by its start, at the bottom.
        let (top, bottom) = (d.view.px(P2(2000.0, 7000.0)).1, d.view.px(P2(2000.0, -1000.0)).1);
        assert!(a[3] < top && b[1] > bottom, "the first above its end, the second below its start: {a:?} {b:?}");
        // Alone, the first is lettered as it was.
        let mut alone = house();
        alone
            .execute("reference_plane", &serde_json::json!({"name": "Center (Left/Right)", "start": [2000, -1000], "end": [2000, 7000]}))
            .unwrap();
        let only = alone.model.elements.iter().find_map(|(i, e)| matches!(e, Element::RefPlane(_)).then_some(*i)).unwrap();
        assert_eq!(lettering_box(&plan(&alone.model, level, 800, 600), only), a, "a plane alone is named where it was");
        // A section across both: their traces upright, their names inside the frame, apart.
        let cut = id(s.execute("section", &serde_json::json!({"start": [-1000, 1500], "end": [9000, 1500]})).unwrap());
        let d = section(&s.model, cut, section_fit(&s.model, cut, 800, 600));
        let (a, b) = (lettering_box(&d, first), lettering_box(&d, second));
        assert!(apart(a, b), "in the section: {a:?} and {b:?}");
        assert!(named_by_its_own_trace(&d, first) && named_by_its_own_trace(&d, second), "each by its own trace");
        assert!(a[1] >= 0.0 && b[3] <= d.view.height as f32 && b[1] > a[3], "the first at the top, the second at the bottom");
    }

    /// Whether the name element `id` letters in `d` touches its own trace: its box within the gap a name keeps from its
    /// trace's end (6 px of annotation) of the dashed line it draws.
    fn named_by_its_own_trace(d: &Drawing, id: Id) -> bool {
        let r = lettering_box(d, id);
        let tol = 6.0 * d.k + 1.5;
        let traces: Vec<&Vec<(f32, f32)>> = d
            .prims
            .iter()
            .zip(&d.owners)
            .filter_map(|(p, o)| match p {
                Prim::Line { pts, dash: Some(_), .. } if *o == Some(id) => Some(pts),
                _ => None,
            })
            .collect();
        traces.iter().flat_map(|pts| pts.windows(2)).any(|w| {
            (0..=400).any(|i| {
                let t = i as f32 / 400.0;
                let (x, y) = (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
                let dx = (r[0] - x).max(x - r[2]).max(0.0);
                let dy = (r[1] - y).max(y - r[3]).max(0.0);
                dx.hypot(dy) <= tol
            })
        })
    }

    /// Four named planes 100 mm apart, in plan and in a section: every name clear of the others and touching its own trace,
    /// so none can be read as its neighbour's.
    #[test]
    fn crowded_plane_names_stay_clear_and_by_their_own_traces() {
        let mut s = house();
        let id = |v: serde_json::Value| v["id"].as_u64().unwrap();
        let mut planes = Vec::new();
        for (k, name) in ["Center (Left/Right)", "Edge", "Near", "Inner Face"].iter().enumerate() {
            let x = 2000.0 + 100.0 * k as f64;
            planes
                .push(id(s.execute("reference_plane", &serde_json::json!({"name": name, "start": [x, -1000], "end": [x, 7000]})).unwrap()));
        }
        let level = s.model.levels()[0].0;
        let cut = id(s.execute("section", &serde_json::json!({"start": [-1000, 1500], "end": [9000, 1500]})).unwrap());
        for (what, d) in
            [("plan", plan(&s.model, level, 800, 600)), ("section", section(&s.model, cut, section_fit(&s.model, cut, 800, 600)))]
        {
            for (i, a) in planes.iter().enumerate() {
                assert!(named_by_its_own_trace(&d, *a), "{what}: plane {i}'s name by its own trace: {:?}", lettering_box(&d, *a));
                for b in &planes[i + 1..] {
                    assert!(apart(lettering_box(&d, *a), lettering_box(&d, *b)), "{what}: names {a} and {b} apart");
                }
            }
        }
    }

    /// F4: a section or an elevation draws each reference plane square to it as Revit's do: its trace, dashed in the reference
    /// planes' green, with its name; one it looks straight at (parallel to it) is not drawn.
    #[test]
    fn a_section_draws_the_reference_planes_square_to_it() {
        let mut s = house();
        let id = |v: serde_json::Value| v["id"].as_u64().unwrap();
        let across =
            id(s.execute("reference_plane", &serde_json::json!({"name": "Across", "start": [3000, -2000], "end": [3000, 8000]})).unwrap());
        let level = id(s
            .execute("reference_plane", &serde_json::json!({"name": "Sill", "start": [0, 0, 900], "end": [8000, 0, 900], "up": [0, 1, 0]}))
            .unwrap());
        let parallel =
            id(s.execute("reference_plane", &serde_json::json!({"name": "Along", "start": [0, 3000], "end": [8000, 3000]})).unwrap());
        let cut = id(s.execute("section", &serde_json::json!({"start": [-1000, 1500], "end": [9000, 1500]})).unwrap());
        let d = section(&s.model, cut, section_fit(&s.model, cut, 800, 600));
        let dashed_green = |p: Id| {
            d.prims
                .iter()
                .zip(&d.owners)
                .any(|(prim, o)| *o == Some(p) && matches!(prim, Prim::Line { dash: Some(_), color, .. } if *color == REFERENCE_PLANE))
        };
        assert!(dashed_green(across), "an upright plane across the section: its trace, upright");
        assert!(dashed_green(level), "a level plane: its trace, level, at its height");
        assert!(lettered_by(&d, across) > 0 && lettered_by(&d, level) > 0, "each named");
        assert_eq!(drawn_by(&d, parallel), 0, "a plane the section looks straight at has no trace in it");
        // The upright one's trace stands at its place along the line, 4000 from its start.
        let x = d.view.px(P2(4000.0, 0.0)).0;
        let upright = d.prims.iter().zip(&d.owners).any(|(prim, o)| {
            *o == Some(across)
                && matches!(prim, Prim::Line { pts, dash: Some(_), .. } if pts.len() == 2 && (pts[0].0 - x).abs() < 1.0 && (pts[1].0 - x).abs() < 1.0)
        });
        assert!(upright, "upright, 4000 along");
    }

    /// A grid's chain (F4): lengths scale with the paper, and its dot never falls below 2 px.
    #[test]
    fn a_grid_dash_scales_with_the_paper_and_keeps_its_dot_visible() {
        let chain = crate::lines::LinePattern(vec![
            crate::lines::Segment::Dash(12.7),
            crate::lines::Segment::Space(3.2),
            crate::lines::Segment::Dot,
            crate::lines::Segment::Space(3.2),
        ]);
        let big = grid_dash(&chain, 5.0).expect("dashed");
        assert!((big[0] - 63.5).abs() < 1e-3 && (big[1] - 16.0).abs() < 1e-3, "{big:?}");
        assert!(big[2] >= 2.0, "the dot survives: {big:?}");
        let small = grid_dash(&chain, 2.5).expect("dashed");
        assert!((small[0] - 31.75).abs() < 1e-3 && small[2] >= 2.0, "{small:?}");
        // A pattern too fine to see draws solid, as any line's does.
        assert_eq!(
            grid_dash(&crate::lines::LinePattern(vec![crate::lines::Segment::Dash(0.1), crate::lines::Segment::Space(0.05)]), 1.0),
            None
        );
    }
}
