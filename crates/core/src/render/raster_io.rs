#[allow(unused_imports)]
use super::*;

/// A number as a dimension shows it: to the hundredth, without trailing zeros.
pub(super) fn figure(x: f64) -> String {
    format!("{}", (x * 100.0).round() / 100.0 + 0.0)
}

/// Fill pattern `p` over `rings` (model mm; `pieces`, the same with their holes cut out, for a solid one) in `color`, its
/// lines thin, started at `placed`'s origin and turned its angle. Lines closer than a pixel are too dense to read: left out,
/// and so are all of them when there would be more than a drawing can hold, which `d.notes` says.
pub(super) fn fill_pattern(
    d: &mut Drawing,
    p: &crate::fills::FillPattern,
    rings: &[Vec<P2>],
    pieces: &[Vec<P2>],
    color: Rgb,
    placed: (P2, f64),
) {
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    if p.is_solid() {
        d.fill(pieces, color);
        d.part = part;
        return;
    }
    let [lo, hi] = d.view.shown();
    let window = (lo, hi);
    // A drafting pattern's mm are the view's paper's.
    let k = match p.target {
        crate::fills::Target::Drafting => (sheet::DENSITY as f32 * d.paper) as f64 / d.view.scale,
        crate::fills::Target::Model => 1.0,
    };
    let closest = p.lines.iter().map(|l| l.spacing).fold(f64::INFINITY, f64::min) * k * d.view.scale;
    if closest >= 1.0 {
        match crate::fills::strokes_placed(p, rings, k, window, 50_000, placed) {
            Some(strokes) => {
                for [a, b] in strokes {
                    d.line(&[a, b], Pen::FINE, color, false);
                }
            }
            None => {
                let who = d.owner.map_or_else(|| "a fill pattern".to_string(), |id| format!("the fill pattern of element {id}"));
                let note =
                    format!("{who} has more lines than a view can hold at this scale, so none is drawn: zoom in, or space its lines wider");
                if d.notes.len() < 32 && !d.notes.contains(&note) {
                    d.notes.push(note);
                }
            }
        }
    }
    d.part = part;
}

pub(super) fn pattern_style(d: &Drawing, cut: bool) -> Option<crate::graphics::Style> {
    let s = d.pattern_styles.get(&d.owner?)?.get(usize::from(cut))?;
    (s.foreground.is_some() || s.background.is_some()).then(|| s.clone())
}

/// The overridden layers, clipped to the same pieces as the original surface. Whether its foreground replaces the material's.
pub(super) fn override_patterns(d: &mut Drawing, m: &Model, pieces: &[Vec<P2>], cut: bool, placed: (P2, f64)) -> bool {
    let Some(s) = pattern_style(d, cut) else { return false };
    for layer in [&s.background, &s.foreground].into_iter().flatten() {
        let Some(p) = layer.pattern.as_ref().and_then(|n| m.fill_patterns.get(n)) else { continue };
        let [r, g, b] = layer.color;
        fill_pattern(d, p, pieces, pieces, Rgb(r, g, b), placed);
    }
    s.foreground.is_some()
}

/// A filled region: over the paper where its type masks, its background pattern, then its foreground, each in its colour
/// (a solid one filled, a drafting one's lengths mm on the view's paper, a model one's mm), then its boundary's lines in
/// their style, unless it has none. A sketch that doesn't close draws nothing.
pub(crate) fn filled_region(d: &mut Drawing, m: &Model, r: &FilledRegion) {
    let Some(t) = m.region_types.get(&r.type_name) else { return };
    let Ok(profile) = crate::sketch::solve(&r.sketch) else { return };
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    // A view's override of the type's foreground or background replaces that layer's pattern and colour.
    let over = pattern_style(d, false);
    let layers: Vec<(&crate::fills::FillPattern, Rgb)> = [
        (&t.background, t.background_color, over.as_ref().and_then(|s| s.background.as_ref())),
        (&t.foreground, t.foreground_color, over.as_ref().and_then(|s| s.foreground.as_ref())),
    ]
    .into_iter()
    .filter_map(|(name, color, layer)| {
        let (name, [cr, cg, cb]) = layer.map_or((name, color), |p| (&p.pattern, p.color));
        Some((name.as_ref().and_then(|n| m.fill_patterns.get(n))?, Rgb(cr, cg, cb)))
    })
    .collect();
    for region in &profile.regions {
        let rings: Vec<Vec<P2>> = std::iter::once(region.outer.clone()).chain(region.holes.iter().cloned()).collect();
        // Its outline less its holes, as convex pieces: a solid fill and a mask need them, and they cost more than a
        // pattern's lines do, which run through the rings as they are.
        let pieces = if t.masking || layers.iter().any(|(p, _)| p.is_solid()) {
            region.holes.iter().fold(vec![region.outer.clone()], |ps, hole| walls::minus(&ps, hole))
        } else {
            Vec::new()
        };
        if t.masking {
            d.fill(&pieces, PAPER);
            regions::mask(d, &pieces);
        }
        let before_patterns = d.prims.len();
        for (p, color) in &layers {
            fill_pattern(d, p, &rings, &pieces, *color, (r.pattern_origin, r.pattern_angle));
        }
        if !t.masking && d.prims.len() > before_patterns {
            regions::foreground(d, m, &rings);
        }
    }
    d.part = part;
    // Each boundary line in its own style, else the region's; an invisible one, or one of a region with invisible lines
    // and no style of its own, not at all.
    for l in r.sketch.iter().filter(|l| !l.invisible) {
        let Some(st) = l.style.as_ref().or(r.line_style.as_ref()).and_then(|n| m.line_styles.get(n)) else { continue };
        let pts = l.points().into_iter().map(|p| d.view.px(p)).collect();
        d.styled(m, st, pts, false);
    }
}

/// A detail line, in its style's pen, colour and pattern: its dashes as long on the paper the view stands for as the
/// pattern says, solid where they'd be too small to see.
pub(crate) fn detail_line(d: &mut Drawing, m: &Model, l: &DetailLine) {
    let Some(st) = m.line_styles.get(&l.style) else { return };
    // A closed one is stroked as a ring, so its dashes and its corner run on round its first point.
    let closed = l.curve.is_closed() && l.insulation.is_none();
    let mut pts: Vec<(f32, f32)> = l.drawn().into_iter().map(|p| d.view.px(p)).collect();
    if closed && pts.len() > 2 {
        pts.pop();
    }
    let [r, g, b] = st.color;
    d.styled(m, st, pts, closed);
    // Its centre marks: a cross 3 mm across on paper, solid.
    if l.centre_mark {
        let arm = d.px((1.5 * sheet::DENSITY) as f32);
        for c in l.curve.centres() {
            let (x, y) = d.view.px(c);
            d.stroke(vec![(x - arm, y), (x + arm, y)], st.pen, Rgb(r, g, b), None, false);
            d.stroke(vec![(x, y - arm), (x, y + arm)], st.pen, Rgb(r, g, b), None, false);
        }
    }
}

/// The edge element `id` draws in plan `key` nearest `at`, within `reach` mm: a straight piece of one of its lines, its
/// ends in plan mm. What Linework picks.
pub fn edge_at(m: &Model, key: Id, id: Id, at: P2, reach: f64) -> Option<(P2, P2)> {
    line_at(m, key, id, at, reach, false)
}

/// Every edge element `id` draws in plan `key` within `reach` mm of `at` (as [`edge_at`] finds one) and a little past it,
/// nearest first: an edge at the rim of the reach is still seen. What says which Linework is on an edge that is drawn.
pub fn edges_at(m: &Model, key: Id, id: Id, at: P2, reach: f64) -> Vec<(P2, P2)> {
    lines_at(m, key, id, at, reach, false).into_iter().map(|(_, a, b)| (a, b)).collect()
}

/// The line of element `id`'s fill pattern in plan `key` nearest `at`, within `reach` mm, its ends in plan mm: what Align
/// moves a region's or a floor's model pattern by.
pub fn pattern_line_at(m: &Model, key: Id, id: Id, at: P2, reach: f64) -> Option<(P2, P2)> {
    line_at(m, key, id, at, reach, true)
}

pub(super) fn line_at(m: &Model, key: Id, id: Id, at: P2, reach: f64, pattern: bool) -> Option<(P2, P2)> {
    lines_at(m, key, id, at, reach, pattern).into_iter().find(|(dist, ..)| *dist <= 10.0).map(|(_, a, b)| (a, b))
}

/// The straight pieces of element `id`'s lines in plan `key` (its fill pattern's, when `pattern`) within `reach` mm of `at`
/// and half a pixel more, nearest first, each with its distance in pixels, 10 of which are `reach`.
pub(super) fn lines_at(m: &Model, key: Id, id: Id, at: P2, reach: f64, pattern: bool) -> Vec<(f64, P2, P2)> {
    // A window round the point, 10 px to `reach`, drawn without the view's own linework (an edge drawn unseen is still one).
    let scale = 10.0 / reach.max(1.0);
    let view = View { angle: 0.0, scale, cx: at.0, cy: at.1, width: 1000, height: 1000 };
    if !pattern {
        let centerlines: Option<Vec<Vec<P2>>> =
            match m.elements.get(id).filter(|e| m.annotation_in(e, key, false) || m.annotation_in(e, key, true)) {
                Some(Element::DetailLine(l)) => Some(vec![l.curve.points()]),
                Some(Element::FilledRegion(r)) => Some(r.sketch.iter().map(|l| l.points()).collect()),
                _ => None,
            };
        if let Some(lines) = centerlines {
            let mut out: Vec<_> = lines
                .iter()
                .flat_map(|pts| pts.windows(2))
                .map(|w| (geom::dist_to_segment(at, w[0], w[1]) * scale, w[0], w[1]))
                .filter(|(d, ..)| *d <= 10.5)
                .collect();
            out.sort_by(|a, b| a.0.total_cmp(&b.0));
            return out;
        }
    }
    let bare;
    let m = match crate::graphics::graphics_of(m, key).filter(|g| !g.linework.is_empty()) {
        Some(_) => {
            let mut c = m.clone();
            if let Some(g) = c.elements.get_mut(c.plan_source(key)).and_then(crate::graphics::graphics_mut) {
                g.linework.clear();
            }
            bare = c;
            &bare
        }
        None => m,
    };
    let d = draw(m, key, view);
    let q = view.px(at);
    let near = |a: (f32, f32), b: (f32, f32)| geom::dist_to_segment(P2(f64::from(q.0), f64::from(q.1)), pt(a), pt(b));
    let mut out: Vec<_> = (d.prims.iter().zip(&d.owners).zip(&d.parts))
        .filter(|((_, o), part)| {
            **o == Some(id) && if pattern { **part == Part::Pattern } else { !matches!(part, Part::Text | Part::Pattern) }
        })
        .flat_map(|((p, _), _)| match p {
            Prim::Line { pts, closed, .. } => segments(pts, *closed),
            _ => Vec::new(),
        })
        .map(|(a, b)| (near(a, b), view.mm(a), view.mm(b)))
        .filter(|(dist, ..)| *dist <= 10.5)
        .collect();
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    out
}

pub(super) fn pt((x, y): (f32, f32)) -> P2 {
    P2(f64::from(x), f64::from(y))
}

/// A line's straight pieces, round to its first point again where it's closed.
pub(super) fn segments(pts: &[(f32, f32)], closed: bool) -> Vec<((f32, f32), (f32, f32))> {
    let mut out: Vec<_> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    if closed && pts.len() > 2 {
        out.extend(pts.last().copied().zip(pts.first().copied()));
    }
    out
}

/// The view's Linework: each edge it lists drawn in its line style, or not at all, where its element draws a line along it
/// (within a pixel of it, as far as the two overlap); the rest of the element's lines as they were. One pass over the
/// drawing: an element's lines are split along its edges one after another, in the order the view lists them.
pub(super) fn linework(d: &mut Drawing, m: &Model, items: &[crate::graphics::Linework]) {
    let px_per_mm = sheet::DENSITY as f32 * d.paper;
    let mut edges: std::collections::HashMap<Id, Vec<Edge>> = std::collections::HashMap::new();
    for l in items {
        let Some(id) = m.elements.id(l.element) else { continue };
        let style = l.style.as_ref().and_then(|n| m.line_styles.get(n)).map(|st| {
            let dash = st.pattern.as_ref().and_then(|p| m.line_patterns.get(p)).and_then(|p| p.dash(px_per_mm));
            EdgeStyle {
                pen: st.pen,
                color: Rgb(st.color[0], st.color[1], st.color[2]),
                dash,
                pattern: st.pattern.as_ref().and_then(|n| m.line_patterns.get(n)).filter(|p| !p.is_dash()).cloned(),
            }
        });
        if l.style.is_some() && style.is_none() {
            continue;
        }
        let (a, b) = (pt(d.view.px(l.from)), pt(d.view.px(l.to)));
        let len = a.dist(b);
        if len < 1e-3 {
            continue;
        }
        edges.entry(id).or_default().push(Edge { a, u: (b - a) * (1.0 / len), len, style, k: px_per_mm });
    }
    if edges.is_empty() {
        return;
    }
    let subs = d.take_subs();
    let prims = std::mem::take(&mut d.prims);
    let (owners, parts, pens) = (std::mem::take(&mut d.owners), std::mem::take(&mut d.parts), std::mem::take(&mut d.pens));
    for ((((prim, owner), part), pen), sub) in prims.into_iter().zip(owners).zip(parts).zip(pens).zip(subs) {
        d.sub = sub;
        let mine = owner.and_then(|id| edges.get(&id)).filter(|_| !matches!(part, Part::Text | Part::Pattern));
        let (Some(mine), Prim::Line { .. }) = (mine, &prim) else {
            keep(d, prim, owner, part, pen);
            continue;
        };
        let mut pieces = vec![(prim, pen)];
        for edge in mine {
            pieces = pieces.into_iter().flat_map(|(prim, pen)| along(prim, pen, edge)).collect();
        }
        for (prim, pen) in pieces {
            let pattern = mine
                .iter()
                .rev()
                .find(|edge| {
                    let Prim::Line { pts, .. } = &prim else { return false };
                    pts.iter().all(|&p| {
                        let p = pt(p) - edge.a;
                        p.cross(edge.u).abs() <= 1.0 && p.dot(edge.u) >= -0.01 && p.dot(edge.u) <= edge.len + 0.01
                    })
                })
                .and_then(|edge| {
                    let style = edge.style.as_ref()?;
                    Some((style.pattern.as_ref()?, style.color, edge.k))
                });
            if let (Some((pattern, color, k)), Prim::Line { pts, .. }, Some(pen)) = (pattern, &prim, pen) {
                for graphic in pattern.geometry(pts, k, d.width(pen), color) {
                    keep(d, graphic.prim, owner, Part::LinePattern, graphic.weighted.then_some(pen));
                }
            } else {
                keep(d, prim, owner, part, pen);
            }
        }
    }
    d.sub = None;
}

/// An edge of Linework in pixels: its start `a`, the way it runs `u` for `len`, and the style it takes (none, unseen).
pub(super) struct Edge {
    pub(super) a: P2,
    pub(super) u: P2,
    pub(super) len: f64,
    pub(super) style: Option<EdgeStyle>,
    pub(super) k: f32,
}

pub(super) struct EdgeStyle {
    pub(super) pen: Pen,
    pub(super) color: Rgb,
    pub(super) dash: Option<Vec<f32>>,
    pub(super) pattern: Option<crate::lines::LinePattern>,
}

/// The line `prim`, split where `edge` begins and ends along it: the pieces on the edge in its style (gone, when it is
/// unseen), the rest as they were. A line off the edge comes back whole.
pub(super) fn along(prim: Prim, pen: Option<Pen>, edge: &Edge) -> Vec<(Prim, Option<Pen>)> {
    let Prim::Line { pts, width, color, dash, closed } = &prim else { return vec![(prim, pen)] };
    let Edge { a, u, len, style, .. } = edge;
    // Each piece of the line, marked when it lies on the edge.
    let mut runs: Vec<(bool, Vec<(f32, f32)>)> = Vec::new();
    let mut put = |on: bool, p: P2, q: P2| {
        let (p, q) = ((p.0 as f32, p.1 as f32), (q.0 as f32, q.1 as f32));
        match runs.last_mut() {
            Some((was, run)) if *was == on && run.last() == Some(&p) => run.push(q),
            _ => runs.push((on, vec![p, q])),
        }
    };
    for (p, q) in segments(pts, *closed) {
        let (p, q) = (pt(p), pt(q));
        let across = |r: P2| (r - *a).cross(*u).abs();
        let (sp, sq) = ((p - *a).dot(*u), (q - *a).dot(*u));
        let (lo, hi) = (sp.min(sq).max(0.0), sp.max(sq).min(*len));
        if across(p) > 1.0 || across(q) > 1.0 || hi - lo < 0.5 {
            put(false, p, q);
            continue;
        }
        // Along from p: before the edge, on it, after it.
        let at = |s: f64| p + (q - p) * ((s - sp) / (sq - sp));
        let (s0, s1) = if sp <= sq { (lo, hi) } else { (hi, lo) };
        let (x0, x1) = (at(s0), at(s1));
        if p.dist(x0) > 0.01 {
            put(false, p, x0);
        }
        put(true, x0, x1);
        if x1.dist(q) > 0.01 {
            put(false, x1, q);
        }
    }
    if !runs.iter().any(|(on, _)| *on) {
        return vec![(prim, pen)];
    }
    runs.into_iter()
        .filter_map(|(on, run)| match (on, style) {
            (false, _) => Some((Prim::Line { pts: run, width: *width, color: *color, dash: dash.clone(), closed: false }, pen)),
            (true, Some(EdgeStyle { pen: p, color: c, dash: k, .. })) => {
                Some((Prim::Line { pts: run, width: *width, color: *c, dash: k.clone(), closed: false }, Some(*p)))
            }
            (true, None) => None,
        })
        .collect()
}

/// `prim` back in the drawing, with its owner, part and pen.
pub(super) fn keep(d: &mut Drawing, prim: Prim, owner: Option<Id>, part: Part, pen: Option<Pen>) {
    d.subs.resize(d.prims.len(), None);
    d.subs.push(d.sub);
    d.prims.push(prim);
    d.owners.push(owner);
    d.parts.push(part);
    d.pens.push(pen);
}

/// A repeating detail's members where it puts them: its regions under its lines and notes.
pub(crate) fn detail_members(d: &mut Drawing, m: &Model, members: &[Element]) {
    for e in members {
        if let Element::FilledRegion(r) = e {
            filled_region(d, m, r);
        }
    }
    for e in members {
        match e {
            Element::DetailLine(l) => detail_line(d, m, l),
            Element::Text(n) => note(d, m, n),
            Element::Table(t) => table::draw(d, m, t),
            _ => {}
        }
    }
}

/// A text note's type, laid out: what its drawing and a front end's editor read.
pub fn note_layout(m: &Model, n: &Note) -> crate::text::Layout {
    let t = m.text_types.get(&n.type_name).cloned().unwrap_or_default();
    crate::text::layout(&t, &n.text, &crate::text::styles(&t, &n.text, n.override_format, &n.runs))
}

/// Where a note's layout lands in a drawing: the pixel of its top left, the pixels a mm of paper is, and how far it is
/// turned, radians clockwise on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteFrame {
    pub at: (f32, f32),
    pub k: f32,
    pub angle: f32,
}

impl NoteFrame {
    /// Point `(x, y)` of the layout (mm, y down) as a pixel of the drawing.
    pub fn px(&self, (x, y): (f64, f64)) -> (f32, f32) {
        let (sin, cos) = self.angle.sin_cos();
        let (x, y) = (x as f32 * self.k, y as f32 * self.k);
        (self.at.0 + x * cos - y * sin, self.at.1 + x * sin + y * cos)
    }

    /// Pixel `p` of the drawing as a point of the layout.
    pub fn mm(&self, p: (f32, f32)) -> (f64, f64) {
        let (sin, cos) = self.angle.sin_cos();
        let (dx, dy) = (p.0 - self.at.0, p.1 - self.at.1);
        let k = self.k.max(f32::EPSILON);
        (f64::from((dx * cos + dy * sin) / k), f64::from((-dx * sin + dy * cos) / k))
    }
}

impl Drawing {
    /// Where note `n` lands in this drawing.
    pub fn note_frame(&self, n: &Note) -> NoteFrame {
        // Counter-clockwise in the view, clockwise on screen.
        NoteFrame { at: self.view.px(n.at), k: self.px(sheet::DENSITY as f32), angle: -(n.angle.to_radians() as f32) }
    }
}

/// A text note: its lines down from its top left corner in its type's lettering, turned as it is, its border when its
/// type has one, and its leader with an arrow at its end.
pub(crate) fn note(d: &mut Drawing, m: &Model, n: &Note) {
    let t = m.text_types.get(&n.type_name).cloned().unwrap_or_default();
    let layout = note_layout(m, n);
    let frame = d.note_frame(n);
    let color = Rgb(t.color[0], t.color[1], t.color[2]);
    lettering(d, &layout, frame, color);
    let off = if t.border { t.border_offset } else { 0.4 * t.size };
    if t.border {
        let [l, top, r, b] = layout.frame(t.border_offset);
        let ring = [(l, top), (r, top), (r, b), (l, b)].into_iter().map(|p| frame.px(p)).collect();
        d.stroke(ring, t.border_pen, color, None, true);
    }
    if let Some(to) = n.leader {
        // From the side nearer where it points.
        let to = d.view.px(to);
        let right = frame.mm(to).0 > layout.width / 2.0;
        let (fx, fy) = (if right { layout.width + off } else { -off }, t.size / 2.0);
        let from = frame.px((fx, fy));
        // A shoulder level with the note, its lettering's height long, always away from the note and never past the point:
        // where two segments meet, and where an arc is pulled toward.
        let side = if right { 1.0 } else { -1.0 };
        let along = (frame.mm(to).0 - fx) * side;
        let reach = side * if along > 0.0 { t.size.min(along) } else { t.size };
        let elbow = frame.px((fx + reach, fy));
        match n.leader_kind {
            LeaderKind::Straight => {
                d.stroke(vec![from, to], Pen::PROJECTION, INK, None, false);
                arrow(d, from, to);
            }
            LeaderKind::TwoSegment => {
                d.stroke(vec![from, elbow, to], Pen::PROJECTION, INK, None, false);
                arrow(d, elbow, to);
            }
            LeaderKind::Curved => {
                // A quadratic curve from the note's side, level out of it and turned toward the point by the shoulder's
                // corner: the same corner a two-segment leader bends at.
                let mut arc = Vec::with_capacity(17);
                for step in 0..=16 {
                    let u = step as f32 / 16.0;
                    let (a, b, c) = ((1.0 - u) * (1.0 - u), 2.0 * u * (1.0 - u), u * u);
                    arc.push((a * from.0 + b * elbow.0 + c * to.0, a * from.1 + b * elbow.1 + c * to.1));
                }
                d.stroke(arc, Pen::PROJECTION, INK, None, false);
                arrow(d, elbow, to);
            }
        }
    }
}

/// Where an annotation instance's own millimetres land: its `at`, turned and, mirrored, reflected, and how many model (or
/// paper) millimetres one of its own is. Its labels stay readable: `text` places them without the mirror.
#[derive(Clone, Copy)]
pub(super) struct AnnotationPlace {
    pub(super) at: P2,
    pub(super) angle: f64,
    pub(super) mirrored: bool,
    pub(super) k: f64,
}

impl AnnotationPlace {
    pub(super) fn point(self, q: P2) -> P2 {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let q = P2(q.0, if self.mirrored { -q.1 } else { q.1 });
        P2(self.at.0 + (q.0 * cos - q.1 * sin) * self.k, self.at.1 + (q.0 * sin + q.1 * cos) * self.k)
    }

    /// A label's anchor, mirrored with the rest of the symbol; its lettering is drawn upright at it.
    pub(super) fn text(self, q: P2) -> P2 {
        self.point(q)
    }
}

/// An annotation family's instance: its fills, lines, arcs, dots and labels, laid out in the family's millimetres. On a
/// sheet one of them is a paper millimetre; in a view it is `scale_with_view`: a paper millimetre, grown by the view's
/// scale, or a model millimetre as it is.
pub(crate) fn annotation_symbol(d: &mut Drawing, m: &Model, a: &Annotation, sheet: bool) {
    let Some(f) = m.families.get(&a.family) else { return };
    if !f.is_annotation() {
        return;
    }
    let values = match f.values(&a.type_name, &a.params) {
        Ok(v) => v,
        Err(e) => {
            note_once(d, format!("annotation {}: {e}", a.family));
            return;
        }
    };
    let k = if sheet || !f.scale_with_view { 1.0 } else { scale_of(m, a.view) };
    annotation_marks(d, m, &a.family, f, &values, a.at, a.angle, a.mirrored, k);
}

/// The paper marks of `family` at `at`, turned by `angle` degrees, in `k` model millimetres a family
/// millimetre: what a placed annotation and a heading's family both draw. `name` is the family's
/// name in the project, for messages.
#[allow(clippy::too_many_arguments)]
pub(crate) fn annotation_marks(
    d: &mut Drawing,
    m: &Model,
    name: &str,
    family: &crate::family::Family,
    values: &BTreeMap<String, crate::family::Val>,
    at: P2,
    angle: f64,
    mirrored: bool,
    k: f64,
) {
    let text_angle = if family.text_upright {
        0.0
    } else if family.text_rotates {
        upright(angle)
    } else {
        angle
    };
    let marks = match crate::family::annotation::marks(family, values) {
        Ok(v) => v,
        Err(e) => {
            note_once(d, format!("annotation {name}: {e}"));
            return;
        }
    };
    let place = AnnotationPlace { at, angle, mirrored, k };
    let px_per_unit = k * d.view.scale;
    // Fills first, so a mask hides the model under the rest of the symbol.
    for mark in &marks {
        let crate::family::annotation::PaperMark::Fill { rings, type_name } = mark else { continue };
        let rings: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|p| place.point(*p)).collect()).collect();
        let Some(first) = rings.first() else { continue };
        let mut pieces = vec![first.clone()];
        for hole in rings.iter().skip(1) {
            pieces = walls::minus(&pieces, hole);
        }
        let part = std::mem::replace(&mut d.part, Part::Pattern);
        let t = m.region_types.get(type_name.as_deref().unwrap_or(crate::fills::SOLID_BLACK));
        let masking =
            t.is_some_and(|t| t.masking) || type_name.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(crate::fills::MASKING));
        if masking {
            d.fill(&pieces, PAPER);
            regions::mask(d, &pieces);
        }
        let mut layers: Vec<(&crate::fills::FillPattern, Rgb)> = Vec::new();
        if let Some(t) = t {
            for (name, color) in [(&t.background, t.background_color), (&t.foreground, t.foreground_color)] {
                if let Some(p) = name.as_ref().and_then(|n| m.fill_patterns.get(n)) {
                    layers.push((p, Rgb(color[0], color[1], color[2])));
                }
            }
        }
        if layers.is_empty() && !masking {
            d.fill(&pieces, Rgb(0, 0, 0));
        }
        for (p, color) in layers {
            fill_pattern(d, p, &rings, &pieces, color, (P2(0.0, 0.0), 0.0));
        }
        d.part = part;
    }
    for mark in &marks {
        match mark {
            crate::family::annotation::PaperMark::Fill { .. } | crate::family::annotation::PaperMark::Dot { .. } => {
                if let crate::family::annotation::PaperMark::Dot { centre, radius } = mark {
                    let (x, y) = (place.point(*centre), *radius * k);
                    // A disc, not a square: a plan's dot is round at any zoom.
                    let ring: Vec<P2> = (0..24)
                        .map(|j| {
                            let (s, c) = (std::f64::consts::TAU * f64::from(j) / 24.0).sin_cos();
                            P2(x.0 + y * c, x.1 + y * s)
                        })
                        .collect();
                    d.fill(&[ring], INK);
                }
            }
            crate::family::annotation::PaperMark::Line { pts, style } => {
                let pts: Vec<P2> = pts.iter().map(|p| place.point(*p)).collect();
                match style.as_deref().and_then(|n| m.line_styles.get(n)) {
                    Some(st) => d.styled(m, st, pts.iter().map(|p| d.view.px(*p)).collect(), false),
                    None => d.line(&pts, Pen::FINE, INK, false),
                }
                if let Some(n) = style
                    && !m.line_styles.contains_key(n)
                {
                    note_once(d, format!("annotation `{name}`: there's no line style `{n}`; Thin Lines is used"));
                }
            }
            crate::family::annotation::PaperMark::Label { at: label_at, height, text, align, text_type, valign, wrap } => {
                let anchor = place.text(*label_at);
                let color = text_type.as_deref().and_then(|n| m.text_types.get(n)).map_or(INK, |t| Rgb(t.color[0], t.color[1], t.color[2]));
                match text_type.as_deref().and_then(|n| m.text_types.get(n)) {
                    Some(t) => {
                        let typed = match wrap {
                            Some(w) => wrap_text(t, text, *w),
                            None => text.clone(),
                        };
                        let layout = crate::text::layout(t, &typed, &[]);
                        let top = match valign {
                            crate::family::VAlign::Top => anchor,
                            crate::family::VAlign::Middle => P2(anchor.0, anchor.1 - layout.height / 2.0),
                            crate::family::VAlign::Bottom => P2(anchor.0, anchor.1 - layout.height),
                        };
                        let frame = NoteFrame { at: d.view.px(top), k: px_per_unit as f32, angle: -(text_angle.to_radians() as f32) };
                        lettering(d, &layout, frame, color);
                    }
                    None => {
                        if let Some(n) = text_type {
                            note_once(d, format!("annotation `{name}`: there's no text type `{n}`; its lettering is used"));
                        }
                        let (sin, cos) = text_angle.to_radians().sin_cos();
                        for line in crate::family::lettering(text, *label_at, *height, *align) {
                            let pts: Vec<P2> = line
                                .iter()
                                .map(|p| {
                                    let d = *p - *label_at;
                                    P2(anchor.0 + (d.0 * cos - d.1 * sin) * k, anchor.1 + (d.0 * sin + d.1 * cos) * k)
                                })
                                .collect();
                            d.line(&pts, Pen::FINE, color, false);
                        }
                    }
                }
            }
        }
    }
}

/// An annotation family's angle kept readable: its top points up, or left at exactly 90°, never
/// down or right, whatever side an elevation looks from.
pub(super) fn upright(mut angle: f64) -> f64 {
    angle %= 360.0;
    if angle > 180.0 {
        angle -= 360.0;
    }
    if angle > 90.0 {
        angle -= 180.0;
    }
    if angle <= -90.0 {
        angle += 180.0;
    }
    angle
}

/// Draw a heading's annotation family at `at`, turned by `angle`: its instance parameters, the
/// owner values its bindings read, and its built-in text as `heading_text`. False when the heading
/// has no family, or it can't be drawn, so the caller draws its built-in mark instead.
#[allow(clippy::too_many_arguments)]
pub(super) fn heading_family(
    d: &mut Drawing,
    m: &Model,
    h: &crate::headings::Heading,
    owner: &BTreeMap<&str, String>,
    default: &str,
    at: P2,
    angle: f64,
    view: Option<Guid>,
    paper: bool,
) -> bool {
    let Some(family) = m.heading_family(h) else { return false };
    let values = match m.heading_values(h, owner, default) {
        Ok(v) => v,
        Err(e) => {
            note_once(d, e);
            return false;
        }
    };
    let k = if paper || !family.scale_with_view { 1.0 } else { view.map_or(1.0, |v| scale_of(m, v)) };
    let offset = h.family.as_ref().map_or([0.0, 0.0], |h| h.offset);
    let at = P2(at.0 + offset[0] * k, at.1 + offset[1] * k);
    let name = h.family.as_ref().map_or("annotation", |f| f.family.as_str());
    annotation_marks(d, m, name, family, &values, at, angle, false, k);
    true
}

/// The owner values a section or elevation heading binds: `{number}`, `{name}`, `{type}`, `{scale}`.
pub(super) fn section_values(m: &Model, v: &Section, view: Option<Guid>) -> BTreeMap<&'static str, String> {
    let t = m.section_type(v);
    let scale = view.map_or_else(|| "1:100".to_string(), |id| format!("1:{}", scale_of(m, id)));
    BTreeMap::from([
        ("number", v.number.as_deref().map(|n| t.numbering.format(n)).unwrap_or_default()),
        ("name", v.name.clone()),
        ("type", v.type_name.clone().unwrap_or_else(|| crate::headings::DEFAULT_SECTION.to_string())),
        ("scale", scale),
    ])
}

/// The owner values an elevation heading binds: `{number}`, `{name}`, `{type}`, `{scale}`.
pub(super) fn elevation_values(m: &Model, v: &Section, view: Option<Guid>) -> BTreeMap<&'static str, String> {
    let t = m.elevation_type(v);
    let scale = view.map_or_else(|| "1:100".to_string(), |id| format!("1:{}", scale_of(m, id)));
    BTreeMap::from([
        ("number", v.number.as_deref().map(|n| t.numbering.format(n)).unwrap_or_default()),
        ("name", v.name.clone()),
        ("type", v.type_name.clone().unwrap_or_else(|| crate::headings::DEFAULT_ELEVATION.to_string())),
        ("scale", scale),
    ])
}

/// The owner values a level heading binds: `{name}`, `{level}`, `{value}`, `{elevation}`, `{type}`, `{scale}`.
pub(crate) fn level_values(m: &Model, l: &crate::model::Level, scale: f64) -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("name", l.name.clone()),
        ("level", l.name.clone()),
        ("value", m.level_elevation_text(l)),
        ("elevation", format!("{}", m.level_shown(l))),
        ("type", l.type_name.clone().unwrap_or_else(|| crate::elevation_types::DEFAULT_LEVEL.to_string())),
        ("scale", format!("1:{scale}")),
    ])
}

/// The owner values a spot elevation binds: `{value}`, `{elevation}`, `{type}`, `{scale}`.
pub(super) fn spot_values(m: &Model, sp: &crate::model::Spot, scale: f64) -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("value", m.elevation_text(sp)),
        ("elevation", m.spot_reads(sp).map(|z| format!("{z}")).unwrap_or_default()),
        ("type", sp.type_name.clone().unwrap_or_else(|| crate::elevation_types::DEFAULT_SPOT.to_string())),
        ("scale", format!("1:{scale}")),
    ])
}

/// The corners of an annotation instance's box, in the view's own terms: what its plan's extent and its picking need.
pub(super) fn annotation_corners(m: &Model, a: &Annotation) -> Vec<P2> {
    let Some(f) = m.families.get(&a.family).filter(|f| f.is_annotation()) else { return Vec::new() };
    let Ok(values) = f.values(&a.type_name, &a.params) else { return Vec::new() };
    let Ok(Some([lo, hi])) = crate::family::annotation::bounds(f, &values) else { return Vec::new() };
    let k = if f.scale_with_view { scale_of(m, a.view) } else { 1.0 };
    let place = AnnotationPlace { at: a.at, angle: a.angle, mirrored: a.mirrored, k };
    [P2(lo.0, lo.1), P2(hi.0, lo.1), P2(hi.0, hi.1), P2(lo.0, hi.1)].into_iter().map(|p| place.point(p)).collect()
}

/// `text` broken into lines no wider than `width` in the family's millimetres, keeping the lines it has.
pub(super) fn wrap_text(t: &crate::text::TextType, text: &str, width: f64) -> String {
    let mut out = String::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && crate::text::layout(t, &candidate, &[]).width > width {
                out.push_str(&line);
                out.push('\n');
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.pop();
    out
}

pub(super) fn note_once(d: &mut Drawing, note: String) {
    if d.notes.len() < 32 && !d.notes.contains(&note) {
        d.notes.push(note);
    }
}

/// `layout` lettered where `frame` puts it, in `color`: a note's text, or a title block's.
pub(crate) fn lettering(d: &mut Drawing, layout: &crate::text::Layout, frame: NoteFrame, color: Rgb) {
    let from = d.prims.len();
    lettering_fallback(d, layout, frame, color);
    let fallback = d.prims.split_off(from);
    d.owners.truncate(from);
    d.parts.truncate(from);
    d.pens.truncate(from);
    d.subs.truncate(from);
    if !fallback.is_empty() {
        let part = std::mem::replace(&mut d.part, Part::Text);
        d.push(Prim::Text { frame, layout: std::sync::Arc::new(layout.clone()), fallback });
        d.part = part;
    }
}

pub(super) fn lettering_fallback(d: &mut Drawing, layout: &crate::text::Layout, frame: NoteFrame, color: Rgb) {
    let f = |(x, y): (f32, f32)| frame.px((f64::from(x), f64::from(y)));
    let k = frame.k;
    let part = std::mem::replace(&mut d.part, Part::Text);
    let drawn = layout.drawn();
    for letter in &drawn.fill {
        d.push(Prim::Fill { rings: letter.iter().map(|r| r.iter().copied().map(f).collect()).collect(), color });
    }
    for (pts, width) in drawn.strokes {
        d.push(Prim::Line { pts: pts.into_iter().map(f).collect(), width: (width * k).max(1.0), color, dash: None, closed: false });
    }
    for (a, b) in drawn.underlines {
        d.push(Prim::Line {
            pts: vec![frame.px(a), frame.px(b)],
            width: (drawn.underline_width * k).max(1.0),
            color,
            dash: None,
            closed: false,
        });
    }
    d.part = part;
}

/// Where lettering with its top left at paper point `top_left`, turned `angle` degrees counter-clockwise, lands in `d`.
pub(crate) fn frame_at(d: &Drawing, top_left: P2, angle: f64) -> NoteFrame {
    NoteFrame { at: d.view.px(top_left), k: d.px(sheet::DENSITY as f32), angle: -(angle.to_radians() as f32) }
}

/// A spot elevation's mark at pixel `at`: the marker its type draws standing on the point, and the height it reads over a
/// line beside it.
pub(super) fn spot_mark(d: &mut Drawing, m: &Model, sp: &crate::model::Spot, (x, y): (f32, f32), anchor: P2) {
    let t = m.spot_elevation_type(sp);
    let text = m.spot_heading_text(sp);
    if t.symbol == crate::elevation_types::SpotElevationSymbol::AnnotationFamily && t.heading.family.is_some() {
        let paper = m.sheet(sp.view).is_some();
        let scale = if paper { 1.0 } else { scale_of(m, sp.view) };
        let owner = spot_values(m, sp, scale);
        if heading_family(d, m, &t.heading, &owner, &text, anchor, 0.0, Some(sp.view), paper) {
            return;
        }
    }
    let from = d.prims.len();
    let triangle = t.symbol == crate::elevation_types::SpotElevationSymbol::Triangle;
    // Laid out at k = 1 and grown once with the view below (`d.grow`): `d.px` here would scale it twice.
    let half = if triangle { t.symbol_size as f32 } else { 0.0 };
    let rise = t.symbol_size as f32 * 1.6;
    if triangle {
        d.push(Prim::Fill { rings: vec![vec![(x, y), (x + half, y - rise), (x - half, y - rise)]], color: INK });
    }
    let tt = crate::elevation_types::ElevationLettering::lettering(&t);
    let layout = crate::text::layout(&tt, &text, &crate::text::styles(&tt, &text, false, &[]));
    let (w, h) = (label_width(&layout, &text, sheet::DENSITY as f32), layout.size as f32 * sheet::DENSITY as f32);
    let (tx, ty) = (t.heading.text_offset[0] as f32, t.heading.text_offset[1] as f32);
    let (cx, cy) = (x + 7.0 + w / 2.0 + tx, y - rise - h / 2.0 + ty);
    if triangle {
        // The shelf belongs to the triangle; a rectangle frame or no marker has none.
        d.stroke(vec![(x - half, y - rise), (x + 9.0 + w, y - rise)], Pen::PROJECTION, INK, None, false);
    }
    if t.symbol == crate::elevation_types::SpotElevationSymbol::Rectangle {
        // A rectangle round the label, as Ukrainian drawings mark a level.
        let pad = 2.0;
        let rect = vec![
            (cx - w / 2.0 - pad, cy - h / 2.0 - pad),
            (cx + w / 2.0 + pad, cy - h / 2.0 - pad),
            (cx + w / 2.0 + pad, cy + h / 2.0 + pad),
            (cx - w / 2.0 - pad, cy + h / 2.0 + pad),
        ];
        let paper: Vec<P2> = rect.iter().map(|&p| d.view.mm(p)).collect();
        d.fill(&[paper], PAPER);
        d.stroke(rect, Pen::PROJECTION, INK, None, true);
    }
    draw_label(d, &layout, &text, (cx, cy), tt.color, sheet::DENSITY as f32);
    d.grow(from, (x, y));
}

/// The width, px, `text` takes in `layout` at `k` pixels a paper millimetre: our lettering's own strokes, else its advance.
pub(super) fn label_width(layout: &crate::text::Layout, text: &str, k: f32) -> f32 {
    if layout.font.eq_ignore_ascii_case(crate::text::LETTERING) {
        font::width(text, layout.size as f32 * k)
    } else {
        layout.width as f32 * k
    }
}

/// `layout` centred on pixel `center`, in its own lettering and colour, laid out at k = 1: the mark that calls it grows it
/// once with the view.
pub(super) fn draw_label(d: &mut Drawing, layout: &crate::text::Layout, text: &str, center: (f32, f32), color: [u8; 3], k: f32) {
    let ink = Rgb(color[0], color[1], color[2]);
    if layout.font.eq_ignore_ascii_case(crate::text::LETTERING) {
        // Our single-stroke lettering is `Drawing::text`'s own: exact, and what every drawing drew before types.
        d.text(text, center, layout.size as f32 * k, ink);
        return;
    }
    // Its capitals' height, as `Drawing::text` centres a label: not the line's descender and leading.
    let (w, h) = (layout.width as f32, layout.size as f32);
    let origin = (center.0 - w * k / 2.0, center.1 - h * k / 2.0);
    let at = |(x, y): (f32, f32)| (origin.0 + x * k, origin.1 + y * k);
    // `Part::Text` is what tells the canvas to fill these rings by the non-zero rule, holes and all; an ordinary fill
    // triangulates each ring on its own and would blacken a `0`.
    let part = std::mem::replace(&mut d.part, Part::Text);
    let drawn = layout.drawn();
    for glyph in &drawn.fill {
        let rings = glyph.iter().map(|ring| ring.iter().copied().map(at).collect()).collect();
        d.push(Prim::Fill { rings, color: ink });
    }
    for (pts, width) in &drawn.strokes {
        let pts: Vec<(f32, f32)> = pts.iter().copied().map(at).collect();
        d.push(Prim::Line { pts, width: (width * k).max(1.0), color: ink, dash: None, closed: false });
    }
    for (a, b) in &drawn.underlines {
        d.push(Prim::Line {
            pts: vec![at((a.0 as f32, a.1 as f32)), at((b.0 as f32, b.1 as f32))],
            width: (drawn.underline_width * k).max(1.0),
            color: ink,
            dash: None,
            closed: false,
        });
    }
    d.part = part;
}

/// The location's angle is clockwise from project north. The plan's counter-clockwise turn puts true north back up.
pub(super) fn north_arrow(d: &mut Drawing, m: &Model, at: P2) {
    let (east, north) = (m.site().rotation - d.view.angle).to_radians().sin_cos();
    let (dx, dy) = (east as f32, -north as f32);
    let base = d.view.px(at);
    let zoom = d.k;
    let point = |forward, side| (base.0 + zoom * (forward * dx - side * dy), base.1 + zoom * (forward * dy + side * dx));
    let tip = point(32.0, 0.0);
    d.stroke(vec![base, tip], BY_CATEGORY, INK, None, false);
    d.stroke(vec![point(22.0, -5.0), tip, point(22.0, 5.0)], BY_CATEGORY, INK, None, false);
    d.text("N", point(44.0, 0.0), d.px(10.0), INK);
}

/// A spot slope: from its point an arrow 24 px long pointing downhill, and the fall over it, as `1.5%`; on the level, `0%`
/// alone; `?` while its host has no top there.
pub(super) fn slope_mark(d: &mut Drawing, at: P2, read: Option<(f64, Option<P2>)>) {
    let from = d.prims.len();
    let (x, y) = d.view.px(at);
    let text = read.map_or_else(|| "?".into(), |(f, _)| format!("{}%", figure(f)));
    let w = font::width(&text, 10.0);
    match read.and_then(|(_, way)| way) {
        Some(way) => {
            // Downhill on paper: the way in plan, as the view turns it, 24 px long.
            let (fx, fy) = d.view.px(at + way * 1000.0);
            let (dx, dy) = (fx - x, fy - y);
            let n = dx.hypot(dy).max(1e-6);
            let (ux, uy) = (dx / n, dy / n);
            let tip = (x + ux * 24.0, y + uy * 24.0);
            d.stroke(vec![(x, y), tip], Pen::PROJECTION, INK, None, false);
            let back = (tip.0 - ux * 6.0, tip.1 - uy * 6.0);
            let side = (-uy * 3.0, ux * 3.0);
            d.push(Prim::Fill {
                rings: vec![vec![tip, (back.0 + side.0, back.1 + side.1), (back.0 - side.0, back.1 - side.1)]],
                color: INK,
            });
            // Its fall beside the arrow's middle, upright.
            d.text(&text, (x + ux * 12.0 + w / 2.0 + 4.0 * uy.abs(), y + uy * 12.0 - 8.0), 10.0, INK);
        }
        None => d.text(&text, (x + w / 2.0 + 4.0, y - 8.0), 10.0, INK),
    }
    d.grow(from, (x, y));
}

/// A level's label marker at the end `at` of its line: an open triangle pointing down, or a circle, as its type says.
pub(super) fn level_marker(d: &mut Drawing, (x, y): (f32, f32), t: &crate::elevation_types::LevelType) {
    let size = d.px(t.symbol_size as f32);
    match t.symbol {
        crate::elevation_types::LevelSymbol::None => {}
        crate::elevation_types::LevelSymbol::Triangle => {
            d.stroke(vec![(x, y), (x - size / 2.0, y - size), (x + size / 2.0, y - size)], Pen::PROJECTION, INK, None, true);
        }
        crate::elevation_types::LevelSymbol::AnnotationFamily => {}
        crate::elevation_types::LevelSymbol::Circle => {
            let r = size / 2.0;
            let ring: Vec<(f32, f32)> = (0..32)
                .map(|i| {
                    (
                        x + r * (f64::from(i) * std::f64::consts::PI / 16.0).cos() as f32,
                        y + r * (f64::from(i) * std::f64::consts::PI / 16.0).sin() as f32,
                    )
                })
                .collect();
            d.stroke(ring, Pen::PROJECTION, INK, None, true);
        }
    }
}

/// A tag: a door's mark in a box, a window's in a hexagon, over a paper fill; any other element's label as plain
/// text over a paper fill; with a leader, a line to the point it names.
pub(super) fn tag(d: &mut Drawing, m: &Model, t: &Tag, rooms: &crate::rooms::Rooms) {
    let Some(anchor) = m.anchor(t.host) else { return };
    let head = anchor + t.offset;
    if t.leader {
        d.line(&[anchor, head], Pen::PROJECTION, INK, false);
    }
    let text = m.tag_text_with(t, rooms);
    let (x, y) = d.view.px(head);
    let from = d.prims.len();
    let (w, h) = ((font::width(&text, 10.0) / 2.0 + 5.0).max(8.0), 8.0);
    let ring = if matches!(m.elements.get(t.host), Some(Element::Window(_))) {
        vec![(x - w - 4.0, y), (x - w, y - h), (x + w, y - h), (x + w + 4.0, y), (x + w, y + h), (x - w, y + h)]
    } else {
        vec![(x - w, y - h), (x + w, y - h), (x + w, y + h), (x - w, y + h)]
    };
    d.push(Prim::Fill { rings: vec![ring.clone()], color: PAPER });
    // Openings' marks sit in a box or a hexagon; anything else's label is plain text.
    if matches!(m.elements.get(t.host), Some(Element::Door(_) | Element::Window(_))) {
        d.stroke(ring, Pen::PROJECTION, INK, None, true);
    }
    d.text(&text, (x, y), 10.0, INK);
    d.grow(from, (x, y));
}

/// A circuit in the plan of its board's level: its home run, a dashed line from its first device toward the board (up to 800 mm,
/// never past the middle) with an arrowhead, and its number in a tag past the head. A circuit with no device, or whose board has no
/// place, is not drawn.
pub(super) fn circuit_mark(d: &mut Drawing, m: &Model, c: &crate::electrical::Circuit) {
    let Some(from) = c.devices.iter().find_map(|g| m.anchor(*g)) else { return };
    let Some(to) = m.anchor(c.panel) else { return };
    let length = from.dist(to);
    if length < 1.0 {
        return;
    }
    let head = from + (to - from).unit() * (length / 2.0).min(800.0);
    d.dashed(&[from, head], Pen::PROJECTION, INK, false);
    let (a, b) = (d.view.px(from), d.view.px(head));
    let from_prim = d.prims.len();
    let (ux, uy) = arrow(d, a, b);
    // The number, in a tag past the arrowhead.
    let text = c.number.to_string();
    let (x, y) = (b.0 + ux * 16.0, b.1 + uy * 16.0);
    let (w, h) = ((font::width(&text, 10.0) / 2.0 + 5.0).max(8.0), 8.0);
    d.push(Prim::Fill { rings: vec![vec![(x - w, y - h), (x + w, y - h), (x + w, y + h), (x - w, y + h)]], color: PAPER });
    d.text(&text, (x, y), 10.0, INK);
    d.grow(from_prim, (x, y));
}

/// The way a section or elevation looks, on screen (y down).
pub(super) fn looking_px(view: &View, v: &Section) -> (f32, f32) {
    let (x, y) = view.along(v.looking());
    let n = x.hypot(y).max(1e-12);
    ((x / n) as f32, (y / n) as f32)
}

/// The section's reference from its one viewport, using the sheet's current number.
pub(super) fn section_reference(m: &Model, id: Id) -> Option<String> {
    let view = m.elements.guid(id)?;
    m.lookup().referrers(&view).find_map(|id| match m.elements.get(id) {
        Some(Element::Viewport(v)) if v.view == view => Some(format!("{}/{}", v.detail_number?, m.sheet(v.sheet)?.number)),
        _ => None,
    })
}

/// A section's line in plan, dashed, with its head at its start (a flag pointing the way it
/// looks, its label and sheet reference behind it) and a tick at its end. Its type says which marks and what text.
pub(super) fn section_mark(d: &mut Drawing, m: &Model, id: Id, v: &Section, view: Option<Guid>) {
    let (a, b) = (d.view.px(v.start), d.view.px(v.end));
    let t = m.section_type(v);
    let dash = d.note_dash(&[18.0, 5.0]);
    d.stroke(vec![a, b], Pen::MEDIUM, INK, dash, false);
    let (lx, ly) = looking_px(&d.view, v);
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let text = m.section_heading_text(v);
    let start_heading = if t.start_marker == crate::headings::SectionMarker::AnnotationFamily {
        t.start_family.clone().map(|family| crate::headings::Heading { family: Some(family), ..Default::default() })
    } else {
        None
    };
    let end_heading = if t.end_marker == crate::headings::SectionMarker::AnnotationFamily {
        t.end_family.clone().map(|family| crate::headings::Heading { family: Some(family), ..Default::default() })
    } else {
        None
    };
    let owner = section_values(m, v, view);
    let angle = (v.end - v.start).1.atan2((v.end - v.start).0).to_degrees();
    let start_drawn = start_heading.is_some_and(|h| heading_family(d, m, &h, &owner, &text, v.start, angle, view, false));
    let end_drawn = end_heading.is_some_and(|h| heading_family(d, m, &h, &owner, &text, v.end, angle, view, false));
    if !start_drawn {
        let from = d.prims.len();
        match t.start_marker {
            crate::headings::SectionMarker::Flag | crate::headings::SectionMarker::AnnotationFamily => {
                d.push(Prim::Fill {
                    rings: vec![vec![a, (a.0 + ux * 12.0, a.1 + uy * 12.0), (a.0 + lx * 12.0, a.1 + ly * 12.0)]],
                    color: INK,
                });
            }
            crate::headings::SectionMarker::Tick => {
                d.stroke(vec![a, (a.0 + lx * 9.0, a.1 + ly * 9.0)], Pen::MEDIUM, INK, None, false);
            }
            crate::headings::SectionMarker::None => {}
        }
        let ink = Rgb(t.text_color[0], t.text_color[1], t.text_color[2]);
        let size = t.text_size as f32;
        let back = font::width(&text, size) / 2.0 + 8.0;
        let at = (a.0 - ux * back + t.heading.text_offset[0] as f32, a.1 - uy * back + t.heading.text_offset[1] as f32);
        d.text(&text, at, size, ink);
        // Keep the reference close to the head even when a long section name reaches the view edge.
        if let Some(reference) = section_reference(m, id) {
            let back = font::width(&reference, size) / 2.0 + 8.0;
            let line = if uy > 0.0 { -1.4 * size } else { 1.4 * size };
            d.text(&reference, (a.0 - ux * back + t.heading.text_offset[0] as f32, at.1 + line), size, ink);
        }
        d.grow(from, a);
    }
    if !end_drawn {
        let from = d.prims.len();
        match t.end_marker {
            crate::headings::SectionMarker::Tick | crate::headings::SectionMarker::AnnotationFamily => {
                d.stroke(vec![b, (b.0 + lx * 9.0, b.1 + ly * 9.0)], Pen::MEDIUM, INK, None, false);
            }
            crate::headings::SectionMarker::Flag => {
                d.push(Prim::Fill {
                    rings: vec![vec![b, (b.0 + ux * 12.0, b.1 + uy * 12.0), (b.0 + lx * 12.0, b.1 + ly * 12.0)]],
                    color: INK,
                });
            }
            crate::headings::SectionMarker::None => {}
        }
        d.grow(from, b);
    }
}

/// The rectangle of the fragment a callout shows, on the view it is a fragment of: what it takes, and what moves with its
/// mark. Drawn in the parent's own line, at its annotation's size.
pub(super) fn detail_boundary(d: &mut Drawing, v: &crate::model::DetailView) {
    let [a, b] = v.region;
    let corners = [a, P2(b.0, a.1), b, P2(a.0, b.1)];
    let pts: Vec<(f32, f32)> = corners.iter().map(|p| d.view.px(*p)).collect();
    d.stroke(pts, Pen::MEDIUM, INK, None, true);
}

/// A detail view's callout in its parent: a circle 8 mm across on the paper, holding its number, and a line to the middle
/// of the fragment it shows. It grows with the view's annotation, as a section's mark does.
pub(super) fn detail_mark(d: &mut Drawing, v: &crate::model::DetailView) {
    // Its circle stands where its mark is, or just outside the fragment's north-east corner before it is moved: 4 mm on
    // the paper, as big as the view's annotation.
    let k = d.k;
    let r = (4.0 * sheet::DENSITY) as f32 * k;
    let (at, target) = match v.mark {
        Some(mark) => {
            let target = detail_boundary_point(v.region, mark);
            (d.view.px(mark), d.view.px(target))
        }
        None => {
            let corner = d.view.px(v.region[1]);
            ((corner.0 + 0.9 * r, corner.1 - 0.9 * r), corner)
        }
    };
    // The leader, from the circle's rim to the fragment's boundary: it stops there, never running on to its middle.
    let (dx, dy) = (target.0 - at.0, target.1 - at.1);
    let len = dx.hypot(dy).max(1e-6);
    d.stroke(vec![(at.0 + dx / len * r, at.1 + dy / len * r), target], Pen::MEDIUM, INK, None, false);
    let ring: Vec<(f32, f32)> = (0..40)
        .map(|i| {
            let t = f64::from(i) * PI / 20.0;
            (at.0 + r * t.cos() as f32, at.1 + r * t.sin() as f32)
        })
        .collect();
    d.push(Prim::Fill { rings: vec![ring.clone()], color: PAPER });
    d.stroke(ring, Pen::BUBBLE, INK, None, true);
    // Its name, shrunk to fit the circle when it is long.
    let text = v.label();
    let per_pixel = font::width(text, 1.0).max(1e-6);
    let height = (10.0 * k).min(1.6 * r / per_pixel).max(4.0 * k);
    d.text(text, at, height, INK);
}

/// Where the ray from the middle of `region` through `from` meets its boundary, mm. A mark outside the fragment draws
/// its leader to the near side; one inside, to the side beyond it.
pub fn detail_boundary_point([lo, hi]: [P2; 2], from: P2) -> P2 {
    let c = (lo + hi) * 0.5;
    let mut d = from - c;
    if d.length() <= TOL {
        d = P2(1.0, 0.0);
    }
    let mut near: Option<f64> = None;
    for x in [lo.0, hi.0] {
        let t = (x - c.0) / d.0;
        let y = c.1 + d.1 * t;
        if d.0.abs() > 1e-12 && t > 0.0 && (lo.1 - TOL..=hi.1 + TOL).contains(&y) {
            near = near.map_or(Some(t), |n| Some(n.min(t)));
        }
    }
    for y in [lo.1, hi.1] {
        let t = (y - c.1) / d.1;
        let x = c.0 + d.0 * t;
        if d.1.abs() > 1e-12 && t > 0.0 && (lo.0 - TOL..=hi.0 + TOL).contains(&x) {
            near = near.map_or(Some(t), |n| Some(n.min(t)));
        }
    }
    near.map_or(c, |t| c + d * t)
}

/// An elevation's marker in plan, where its mark stands (its line's middle unless it was moved apart): a circle with a flag pointing the way it
/// looks, and its label behind it. Its type says which mark and what text.
pub(super) fn elevation_mark(d: &mut Drawing, m: &Model, v: &Section, view: Option<Guid>) {
    const R: f32 = 9.0;
    let t = m.elevation_type(v);
    let c = d.view.px(crate::elevation::mark(v));
    let text = m.elevation_heading_text(v);
    if t.marker == crate::headings::ElevationMarker::AnnotationFamily && t.heading.family.is_some() {
        let owner = elevation_values(m, v, view);
        let line = v.end - v.start;
        let angle = line.1.atan2(line.0).to_degrees();
        if heading_family(d, m, &t.heading, &owner, &text, crate::elevation::mark(v), angle, view, false) {
            return;
        }
    }
    let from = d.prims.len();
    let (lx, ly) = looking_px(&d.view, v);
    match t.marker {
        crate::headings::ElevationMarker::CircleFlag | crate::headings::ElevationMarker::AnnotationFamily => {
            let ring: Vec<(f32, f32)> = (0..32)
                .map(|i| {
                    let t = f64::from(i) * PI / 16.0;
                    (c.0 + R * t.cos() as f32, c.1 + R * t.sin() as f32)
                })
                .collect();
            d.push(Prim::Fill { rings: vec![ring.clone()], color: PAPER });
            d.stroke(ring, Pen::BUBBLE, INK, None, true);
            let side = (-ly * R * 0.8, lx * R * 0.8);
            let flag = vec![(c.0 + side.0, c.1 + side.1), (c.0 + lx * (R + 7.0), c.1 + ly * (R + 7.0)), (c.0 - side.0, c.1 - side.1)];
            d.push(Prim::Fill { rings: vec![flag], color: INK });
        }
        crate::headings::ElevationMarker::Arrow => {
            let side = (-ly * R * 0.6, lx * R * 0.6);
            let arrow = vec![(c.0 + lx * (R + 7.0), c.1 + ly * (R + 7.0)), (c.0 + side.0, c.1 + side.1), (c.0 - side.0, c.1 - side.1)];
            d.push(Prim::Fill { rings: vec![arrow], color: INK });
        }
        crate::headings::ElevationMarker::None => {}
    }
    let ink = Rgb(t.text_color[0], t.text_color[1], t.text_color[2]);
    let size = t.text_size as f32;
    let back = R + 6.0 + font::width(&text, size) / 2.0 * lx.abs() + 6.0 * ly.abs();
    let at = (c.0 - lx * back + t.heading.text_offset[0] as f32, c.1 - ly * back + t.heading.text_offset[1] as f32);
    d.text(&text, at, size, ink);
    d.grow(from, c);
}

/// A grid line drawn in its type's pattern, pen and colour, with a bubble holding its name beyond each end.
pub(super) fn grid(d: &mut Drawing, m: &Model, g: &Grid, start: P2, end: P2, view: Option<Guid>) {
    // A file that names a type it no longer has (a broken file, which `check` wouldn't pass) draws in the project's default.
    let t = m
        .grid_types
        .get(&g.type_name)
        .or_else(|| crate::grids::default_type(&m.grid_types, m.language).and_then(|n| m.grid_types.get(n)))
        .cloned()
        .unwrap_or_default();
    let color = Rgb(t.color[0], t.color[1], t.color[2]);
    // Pixels to a mm of paper: the pattern's and the bubble's lengths are paper mm, as a detail line's are.
    let px_per_mm = sheet::DENSITY as f32 * d.paper;
    let (a, b) = (d.view.px(start), d.view.px(end));
    let dash = t.line_pattern.as_ref().and_then(|n| m.line_patterns.get(n)).and_then(|p| grid_dash(p, px_per_mm));
    d.stroke(vec![a, b], t.line_pen, color, dash, false);
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let dir = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let layout = crate::text::layout(&t.text_type(), &g.name, &[]);
    // Big enough for the name, and never smaller than a quarter of a millimetre of paper across: a ring round nothing reads
    // as a dot on the end of the line.
    let r = (0.6 * t.text_size + layout.width.max(layout.height) / 2.0).max(2.2) as f32 * px_per_mm;
    let mut family = [false, false];
    if t.symbol == crate::grids::GridSymbol::AnnotationFamily {
        let scale = view.map_or_else(|| "1:100".to_string(), |id| format!("1:{}", scale_of(m, id)));
        let owner = BTreeMap::from([("name", g.name.clone()), ("type", g.type_name.clone()), ("scale", scale)]);
        let angle = (end - start).1.atan2((end - start).0).to_degrees();
        family[0] = heading_family(d, m, &t.heading, &owner, &g.name, start, angle, view, false);
        family[1] = heading_family(d, m, &t.heading, &owner, &g.name, end, angle, view, false);
    }
    if t.symbol == crate::grids::GridSymbol::None {
        return;
    }
    for (i, ((x, y), k)) in [(a, -1.0f32), (b, 1.0f32)].into_iter().enumerate() {
        if family[i] {
            continue;
        }
        let c = (x + dir.0 * r * k, y + dir.1 * r * k);
        let ring = (0..32).map(|i| {
            let th = i as f32 * (PI as f32) / 16.0;
            (c.0 + r * th.cos(), c.1 + r * th.sin())
        });
        d.stroke(ring.collect(), t.line_pen, color, None, true);
        // Its name, centred in the bubble: mm of paper, as a note's lettering is.
        let frame = NoteFrame {
            at: (c.0 - layout.width as f32 / 2.0 * px_per_mm, c.1 - layout.height as f32 / 2.0 * px_per_mm),
            k: px_per_mm,
            angle: 0.0,
        };
        lettering_fallback(d, &layout, frame, color);
    }
}

/// Site's three origins where `shows` says a view shows them, and `inside` its crop: the Internal Origin as two arrows along
/// the project's x and y, the Project Base Point as a circle with a cross in it, the Survey Point as a circle with a
/// triangle in it, as Revit draws them. Annotation-sized, and no element's, so never picked.
pub(crate) fn origin_marks(d: &mut Drawing, m: &Model, shows: impl Fn(&str) -> bool, to: impl Fn([f64; 3]) -> Option<P2>) {
    const R: f32 = 9.0;
    const BLUE: Rgb = Rgb(40, 80, 170);
    let ring = |c: (f32, f32)| -> Vec<(f32, f32)> {
        (0..40)
            .map(|i| {
                let t = f64::from(i) * PI / 20.0;
                (c.0 + R * t.cos() as f32, c.1 + R * t.sin() as f32)
            })
            .collect()
    };
    let co = &m.coordinates;
    use crate::coordinates::Point;
    d.owner = Point::Internal.id(m);
    if shows("internalorigin")
        && let Some(at) = to([0.0; 3])
    {
        let (x, y) = d.view.px(at);
        let from = d.prims.len();
        for (ink, (dx, dy)) in [(Rgb(200, 40, 40), (1.0, 0.0)), (Rgb(30, 150, 60), (0.0, -1.0))] {
            let tip = (x + dx * 24.0, y + dy * 24.0);
            d.stroke(vec![(x, y), tip], Pen::PROJECTION, ink, None, false);
            let (px, py) = (-dy, dx);
            let head = vec![
                (tip.0 - dx * 6.0 + px * 3.5, tip.1 - dy * 6.0 + py * 3.5),
                tip,
                (tip.0 - dx * 6.0 - px * 3.5, tip.1 - dy * 6.0 - py * 3.5),
            ];
            d.stroke(head, Pen::PROJECTION, ink, None, false);
        }
        d.grow(from, (x, y));
        d.on_top.extend(d.owner);
    }
    d.owner = Point::Base.id(m);
    if shows("projectbasepoint")
        && let Some(at) = to(co.base)
    {
        let c = d.view.px(at);
        let from = d.prims.len();
        d.stroke(ring(c), Pen::PROJECTION, BLUE, None, true);
        let k = R * std::f32::consts::FRAC_1_SQRT_2;
        d.stroke(vec![(c.0 - k, c.1 - k), (c.0 + k, c.1 + k)], Pen::PROJECTION, BLUE, None, false);
        d.stroke(vec![(c.0 - k, c.1 + k), (c.0 + k, c.1 - k)], Pen::PROJECTION, BLUE, None, false);
        d.grow(from, c);
        d.on_top.extend(d.owner);
    }
    d.owner = Point::Survey.id(m);
    if shows("surveypoint")
        && let Some(at) = to(co.survey)
    {
        let c = d.view.px(at);
        let from = d.prims.len();
        d.stroke(ring(c), Pen::PROJECTION, BLUE, None, true);
        let h = R * 0.8;
        d.stroke(vec![(c.0, c.1 - h), (c.0 + h * 0.87, c.1 + h * 0.5), (c.0 - h * 0.87, c.1 + h * 0.5)], Pen::PROJECTION, BLUE, None, true);
        d.grow(from, c);
        d.on_top.extend(d.owner);
    }
    d.owner = None;
}

/// The on and off lengths of a grid's line pattern in pixels, no segment shorter than 2 px: a dot is 0.01 mm on paper, a
/// fraction of a pixel that a canvas kept between frames loses while a view moves, so the dot of a chain would go.
pub(super) fn grid_dash(pattern: &crate::lines::LinePattern, px_per_mm: f32) -> Option<Vec<f32>> {
    pattern.dash(px_per_mm).map(|dash| dash.into_iter().map(|x| x.max(2.0)).collect())
}

/// A camera's symbol in plan, at its eye: a little body pointing the way it looks, a line to what it looks at, and its name
/// behind it. Drawn as a section's or an elevation's mark is (the symbol grows with the view's annotation).
pub(super) fn camera_mark(d: &mut Drawing, v: &View3D) {
    let Some(cam) = v.camera else { return };
    let a = d.view.px(P2(cam.eye[0], cam.eye[1]));
    let b = d.view.px(P2(cam.target[0], cam.target[1]));
    // The line to what it looks at, dashed, at the model's size.
    let dash = d.dash(&[12.0, 6.0]);
    d.stroke(vec![a, b], Pen::PROJECTION, INK, dash, false);
    // The symbol, drawn at its own size then grown as the view's annotation is.
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (px, py) = (-uy, ux);
    let from = d.prims.len();
    // The body: a small box square to the line, centred a little behind the eye.
    let (back, half, depth) = (-7.0f32, 9.0f32, 8.0f32);
    let c = (a.0 + ux * back, a.1 + uy * back);
    let body = vec![
        (c.0 - ux * depth + px * half, c.1 - uy * depth + py * half),
        (c.0 + ux * depth + px * half, c.1 + uy * depth + py * half),
        (c.0 + ux * depth - px * half, c.1 + uy * depth - py * half),
        (c.0 - ux * depth - px * half, c.1 - uy * depth - py * half),
    ];
    d.push(Prim::Fill { rings: vec![body.clone()], color: PAPER });
    d.stroke(body, Pen::BUBBLE, INK, None, true);
    // The lens: a small dark circle at the front, toward the target.
    let lc = (c.0 + ux * (depth + 3.0), c.1 + uy * (depth + 3.0));
    let ring: Vec<(f32, f32)> = (0..16)
        .map(|i| (lc.0 + 3.5 * (f64::from(i) * PI / 8.0).cos() as f32, lc.1 + 3.5 * (f64::from(i) * PI / 8.0).sin() as f32))
        .collect();
    d.push(Prim::Fill { rings: vec![ring], color: INK });
    // Its name behind the eye, against the way it looks.
    let name_at = (a.0 - ux * (14.0 + font::width(&v.name, 10.0) / 2.0), a.1 - uy * (14.0 + font::width(&v.name, 10.0) / 2.0));
    d.text(&v.name, name_at, 10.0, INK);
    d.grow(from, a);
}

/// The eye of the nearest camera whose mark (body, lens or name) the cursor at pixel `at` is over, so that a click on
/// the mark lands on the camera's eye, never on a corner of its symbol. None off a camera's mark. The body, lens and
/// name sizes are those `render::camera_mark` draws with.
pub fn camera_at(m: &Model, level: Id, v: &View, at: (f32, f32)) -> Option<(Id, P2)> {
    let (x, y) = at;
    let plan = m.plan_level(level).unwrap_or(level);
    // The 3D views from the lookup, rather than every element: the snap asks this at every frame of a tool drawing.
    m.lookup()
        .rare("view3d")
        .filter_map(|id| Some((id, m.elements.get(id)?)))
        .filter_map(|(id, e)| {
            let Element::View3D(view) = e else { return None };
            let c = view.camera?;
            if m.camera_level(c.eye[2]) != Some(plan) {
                return None;
            }
            let eye = P2(c.eye[0], c.eye[1]);
            let target = P2(c.target[0], c.target[1]);
            let a = v.px(eye);
            let b = v.px(target);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = if len > 1e-6 { (dx / len, dy / len) } else { (1.0, 0.0) };
            let (px, py) = (-uy, ux);
            let (back, half, depth) = (-7.0, 9.0, 8.0);
            let c = (a.0 + ux * back, a.1 + uy * back);
            let body = [
                (c.0 - ux * depth + px * half, c.1 - uy * depth + py * half),
                (c.0 + ux * depth + px * half, c.1 + uy * depth + py * half),
                (c.0 + ux * depth - px * half, c.1 + uy * depth - py * half),
                (c.0 - ux * depth - px * half, c.1 - uy * depth - py * half),
            ];
            let lens = (c.0 + ux * (depth + 3.0), c.1 + uy * (depth + 3.0));
            let w = font::width(&view.name, 10.0);
            let name = (a.0 - ux * (14.0 + w / 2.0), a.1 - uy * (14.0 + w / 2.0));
            let on_body = inside_polygon((x, y), &body);
            let on_lens = (x - lens.0).powi(2) + (y - lens.1).powi(2) <= 5.5f32.powi(2);
            let on_name = (x - name.0).abs() <= w / 2.0 + 2.0 && (y - name.1).abs() <= 7.0;
            (on_body || on_lens || on_name).then_some(((x - a.0).powi(2) + (y - a.1).powi(2), id, eye))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id, eye)| (id, eye))
}

/// Whether `p` lies inside `polygon`, by the even-odd rule. A camera's mark is a turned box, so its corners are not
/// axis-aligned.
pub(super) fn inside_polygon(p: (f32, f32), polygon: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = polygon.len().saturating_sub(1);
    for i in 0..polygon.len() {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub(super) fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

/// A dash's lengths, a space between each: as SVG's `stroke-dasharray` and PDF's `d` take them.
pub(crate) fn spaced(dash: &[f32]) -> String {
    dash.iter().map(f32::to_string).collect::<Vec<_>>().join(" ")
}

/// SVG path data for a polyline or ring.
pub(super) fn path_data(pts: &[(f32, f32)], closed: bool) -> String {
    let mut s = String::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        let _ = write!(s, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { " L" });
    }
    if closed {
        s.push_str(" Z");
    }
    s
}

pub fn svg(d: &Drawing) -> String {
    let (w, h) = (d.view.width, d.view.height);
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{}"/>"#,
        hex(PAPER)
    );
    for (i, p) in d.paint_prims() {
        let _ = match p {
            Prim::Text { .. } => continue,
            Prim::Fill { rings, color } => {
                let data: Vec<String> = rings.iter().map(|r| path_data(r, true)).collect();
                write!(s, r#"<path d="{}" fill="{}"/>"#, data.join(" "), hex(*color))
            }
            Prim::Line { pts, width, color, dash, closed } => {
                let dash = dash.as_ref().map_or_else(String::new, |d| format!(r#" stroke-dasharray="{}""#, spaced(d)));
                // A hairline (pen 0) is one pixel of whatever shows the SVG, at any zoom.
                let width = if *width > 0.0 { format!(r#"{width}""#) } else { r#"1" vector-effect="non-scaling-stroke""#.to_string() };
                write!(
                    s,
                    r#"<path d="{}" fill="none" stroke="{}" stroke-width="{width} stroke-linecap="round" stroke-linejoin="{}"{dash}/>"#,
                    path_data(pts, *closed),
                    hex(*color),
                    if d.mitred(i) { "miter" } else { "round" }
                )
            }
            Prim::Image { at, width, height, rgba, angle, .. } => {
                match picture(*width, *height, rgba).and_then(|pm| pm.encode_png().ok()) {
                    Some(png) => {
                        let turn = if angle.is_finite() && *angle != 0.0 {
                            format!(
                                r#" transform="rotate({} {} {})""#,
                                angle.to_degrees(),
                                at.0 + *width as f32 / 2.0,
                                at.1 + *height as f32 / 2.0
                            )
                        } else {
                            String::new()
                        };
                        write!(
                            s,
                            r#"<image x="{}" y="{}" width="{width}" height="{height}"{turn} href="data:image/png;base64,{}"/>"#,
                            at.0,
                            at.1,
                            crate::commands::base64(&png)
                        )
                    }
                    None => Ok(()),
                }
            }
        };
    }
    s.push_str("</svg>\n");
    s
}

pub(super) fn path(rings: &[&[(f32, f32)]], closed: bool) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for ring in rings {
        for (i, &(x, y)) in ring.iter().enumerate() {
            if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
        }
        if closed {
            pb.close();
        }
    }
    pb.finish()
}

/// `d`'s pixels, row by row as red, green, blue and alpha, drawn on paper or over `under` (a section's picture at its size):
/// what a front end shows as a texture.
pub fn rgba(d: &Drawing, under: Option<&view3d::Image>) -> Result<Vec<u8>, String> {
    let mut pm = match under.filter(|i| i.width == d.view.width && i.height == d.view.height) {
        Some(i) => picture(i.width, i.height, &i.rgba).ok_or("the image size is out of range")?,
        None => {
            let mut pm = Pixmap::new(d.view.width, d.view.height).ok_or("the image size is out of range")?;
            pm.fill(Color::from_rgba8(PAPER.0, PAPER.1, PAPER.2, 255));
            pm
        }
    };
    paint(&mut pm, d, Transform::identity(), None);
    Ok(pm.take())
}

/// A family's floor plan (F4), as Revit's family editor draws it: the project's plan of `level` (`draw`), and over it each
/// component's forms seen from above whatever their height (a family's plan sees all of it), and where a form crosses the
/// cut plane, its cut outline in the cut pen ([`crate::family::views::plan_cut`]). Project plans never cut a component.
pub(crate) fn family_plan(m: &Model, level: Id, view: View) -> Drawing {
    let mut d = draw(m, level, view);
    let cut = m.level(level).map_or(crate::model::CUT_HEIGHT, |l| l.view_range.cut);
    let look = Look::of(m, level);
    let mut extra = Drawing::new(view);
    (extra.k, extra.paper, extra.detail, extra.weights) = (d.k, d.paper, d.detail, d.weights);
    for (&id, e) in m.elements.iter() {
        let Element::Component(c) = e else { continue };
        if !look.shows(id) {
            continue;
        }
        let mut pieces = m.component_pieces(c);
        pieces.retain(|p| plan_draws(p, d.detail, cut));
        extra.owner = Some(id);
        extra.part(Part::Projection);
        component(&mut extra, m, &pieces, false);
        extra.part(Part::Cut);
        for p in pieces.iter().filter(|p| p.bottom < cut && p.top > cut) {
            for ring in crate::family::views::plan_cut(&p.tris, cut) {
                extra.line(&ring, Pen::CUT, INK, true);
            }
        }
    }
    extra.owner = None;
    extra.part(Part::Projection);
    extra.by_category(|o, sub| style_of(m, o, sub));
    look.dress(&mut extra);
    extra.weigh(|o| annotates(m, o));
    let subs = extra.take_subs();
    for ((((prim, owner), part), pen), sub) in extra.prims.into_iter().zip(extra.owners).zip(extra.parts).zip(extra.pens).zip(subs) {
        d.subs.resize(d.prims.len(), None);
        d.subs.push(sub);
        d.prims.push(prim);
        d.owners.push(owner);
        d.parts.push(part);
        d.pens.push(pen);
    }
    d
}

/// A picture of `width` x `height` premultiplied RGBA pixels as a PNG: what a front end's screenshot is written as.
pub fn rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(format!("{} bytes aren't a picture of {width} x {height}", rgba.len()));
    }
    picture(width, height, rgba).ok_or("the image size is out of range")?.encode_png().map_err(|e| e.to_string())
}

pub fn png(d: &Drawing) -> Result<Vec<u8>, String> {
    let mut pm = Pixmap::new(d.view.width, d.view.height).ok_or("the image size is out of range")?;
    pm.fill(Color::from_rgba8(PAPER.0, PAPER.1, PAPER.2, 255));
    paint(&mut pm, d, Transform::identity(), None);
    pm.encode_png().map_err(|e| e.to_string())
}

/// The most pixels [`raster`] makes: a page at 1200 dpi on A0 is about 700 million, too many for memory; this is A1 at 600.
pub const MAX_RASTER_PIXELS: u64 = 300_000_000;

/// `d` painted on white paper `width` × `height` px, each of its pixels `k` of the paper's and the drawing's origin at `(x, y)`
/// of it, painted only inside `clip` (left, top, width, height, px) when there is one: its pixels as RGBA, row by row, every
/// one opaque. What a page printed from a drawing at a scale is made of.
pub fn raster(d: &Drawing, width: u32, height: u32, k: f32, (x, y): (f32, f32), clip: Option<[f32; 4]>) -> Result<Vec<u8>, String> {
    if u64::from(width) * u64::from(height) > MAX_RASTER_PIXELS {
        return Err(format!("a picture {width} × {height} px is too large to make; lower its resolution"));
    }
    if !(k.is_finite() && k > 0.0 && x.is_finite() && y.is_finite()) {
        return Err("the drawing's place on the picture is not a number".to_string());
    }
    let mut pm = Pixmap::new(width, height).ok_or("the image size is out of range")?;
    pm.fill(Color::from_rgba8(PAPER.0, PAPER.1, PAPER.2, 255));
    let mask = match clip {
        Some([l, t, w, h]) => {
            let mut mask = tiny_skia::Mask::new(width, height).ok_or("the image size is out of range")?;
            let rect = tiny_skia::Rect::from_xywh(l, t, w, h).ok_or("the printable area is empty")?;
            mask.fill_path(&PathBuilder::from_rect(rect), FillRule::Winding, false, Transform::identity());
            Some(mask)
        }
        None => None,
    };
    paint(&mut pm, d, Transform::from_row(k, 0.0, 0.0, k, x, y), mask.as_ref());
    Ok(pm.take())
}

/// A picture's pixels as a pixmap.
pub(super) fn picture(width: u32, height: u32, rgba: &[u8]) -> Option<Pixmap> {
    Pixmap::from_vec(rgba.to_vec(), IntSize::from_wh(width, height)?)
}

/// The display list drawn over what `pm` holds.
pub(super) fn paint(pm: &mut Pixmap, d: &Drawing, t: Transform, clip: Option<&tiny_skia::Mask>) {
    for (i, p) in d.paint_prims() {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        match p {
            Prim::Text { .. } => continue,
            Prim::Fill { rings, color } => {
                paint.set_color_rgba8(color.0, color.1, color.2, 255);
                let rings: Vec<&[(f32, f32)]> = rings.iter().map(Vec::as_slice).collect();
                if let Some(path) = path(&rings, true) {
                    pm.fill_path(&path, &paint, FillRule::Winding, t, clip);
                }
            }
            Prim::Line { pts, width, color, dash, closed } => {
                paint.set_color_rgba8(color.0, color.1, color.2, 255);
                let stroke = Stroke {
                    width: *width,
                    line_cap: LineCap::Round,
                    line_join: if d.mitred(i) { LineJoin::Miter } else { LineJoin::Round },
                    dash: dash.clone().and_then(|d| StrokeDash::new(d, 0.0)),
                    ..Stroke::default()
                };
                if let Some(path) = path(&[pts], *closed) {
                    pm.stroke_path(&path, &paint, &stroke, t, clip);
                }
            }
            Prim::Image { at, width, height, rgba, angle, .. } => {
                if let Some(img) = picture(*width, *height, rgba) {
                    let turned = angle.is_finite() && *angle != 0.0;
                    // At its own size it lands on whole pixels, as it always has; scaled or turned, it is smoothed.
                    let (x, y, quality) = if t.is_identity() && !turned {
                        (at.0.round() as i32, at.1.round() as i32, tiny_skia::FilterQuality::Nearest)
                    } else {
                        (0, 0, tiny_skia::FilterQuality::Bilinear)
                    };
                    let mut t = if t.is_identity() && !turned { t } else { t.pre_translate(at.0, at.1) };
                    if turned {
                        t = t.pre_rotate_at(angle.to_degrees(), *width as f32 / 2.0, *height as f32 / 2.0);
                    }
                    pm.draw_pixmap(x, y, img.as_ref(), &PixmapPaint { quality, ..PixmapPaint::default() }, t, clip);
                }
            }
        }
    }
}
