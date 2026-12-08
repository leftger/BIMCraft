//! The plan canvas: a level's floor plan as `render::draw` lays it out (its reflected ceiling plan as
//! `render::draw_ceiling` does), panned and zoomed. Over it:
//! selection (click, Ctrl adds, Shift takes away, Tab for what's underneath, boxes), dragging,
//! the tools' points, temporary dimensions, and previews of what a click would do.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Weak};

use bimcraft_core::alignment::{AlignmentAxis, AlignmentResult};
use bimcraft_core::geom::{self, P2, micron};
use bimcraft_core::model::{
    Clearance, Column, Component, DEFAULT_HEIGHT, DimKind, Dimension, Element, Extrusion, Face, Floor, Id, Landing, Line, MAX_COORD, Mass,
    Model, Ramp, Reference, Roof, Section, Spot, Stair, TOL, Tag, Wall,
};
use bimcraft_core::render::{self, Drawing, Prim, Rgb, View};
use bimcraft_core::snap::{self, Found, Kind, Reach, Snaps};
use bimcraft_core::view3d::shape_snap_plan;
use bimcraft_core::walls::{self, Axis};
use bimcraft_core::{floor_outline_faces, opening_of};
use egui::{
    Align, Align2, Color32, ColorImage, Event, FontId, Key, Layout, Mesh, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, TextEdit, TextureHandle, TextureId, TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use serde_json::{Value, json};

use crate::draw;
use crate::icons::Icon;
use crate::lang::{t, tf};
use crate::properties::number;
use crate::style::{GuideInk, GuideStyle, canvas_pal, guide_ink, lit_pal, pal};
use crate::{BimApp, Sheet, Status, Tool, icon_button, top_params};

/// How near the cursor an element is picked, in px.
pub(crate) const PICK: f32 = 6.0;
/// How near the cursor a click snaps to a wall's end or a point of the chain, in px.
pub(crate) const SNAP: f64 = 10.0;
/// Zoom limits, px per mm: from 1000 km to 2 cm across 1000 px.
const SCALE: (f64, f64) = (1e-6, 50.0);
/// How long a press may last and still be a click, wherever the hand went meanwhile, in seconds: a
/// click is over in a tenth of a second or so, and a drag that means to move something takes longer.
// ponytail: one number for every hand; make it a setting if it needs tuning.
const QUICK: f64 = 0.2;
/// How far a box may be dragged, px each way, and still be the click where it began, however long the press: a slow click
/// or a shaky one, which egui calls a drag once it is held past its click's time. Sketch mode's box and a family's (FE-20).
pub(crate) const STILL: f32 = 6.0;

/// A level's view: px per mm and the model point at the canvas centre.
#[derive(Clone, Copy, Debug)]
struct Camera {
    scale: f64,
    cx: f64,
    cy: f64,
}

/// A drag with the primary button.
#[derive(Clone, Copy, Debug)]
enum Drag {
    /// Moving the selection, from where the press snapped.
    Move { base: P2 },
    /// A selection box, from the pixel first pressed.
    Box((f32, f32)),
}

/// Edit Dimension References: the dimension being edited, its references as they are being picked, and where its line goes.
#[derive(Clone, Debug)]
pub(crate) struct DimensionRefsEdit {
    pub(crate) id: Id,
    pub(crate) refs: Vec<Reference>,
    pub(crate) at: P2,
}

/// How a dimension's number is drawn: its size, and the ink of the numbers a click turns into a field.
#[derive(Clone, Copy)]
struct NumberInk {
    size: f32,
    color: Color32,
}

/// Geometry does not change when the pointer, selection, tool or theme changes.
/// Keep one drawing per canvas, bounded to its latest model and framing.
#[derive(Default, Clone)]
pub(crate) struct PlanCache {
    shown: Option<PlanShot>,
    /// The pictures (a scan's) of the drawing shown, on the graphics card.
    pub(crate) pictures: Option<(Weak<Drawing>, Vec<TextureHandle>)>,
    /// Its triangles on the graphics card.
    pub(crate) retained: crate::retained::Retained,
    /// Who makes the next drawing while a view moves.
    work: PlanWork,
    /// What each room lit so far covers, of the model it was found in.
    outlines: Option<(Weak<Model>, HashMap<Id, RoomOutline>)>,
    /// What the drawing shown was drawn of, for the next of the same view after an edit to draw again only what it changed.
    kept: Kept,
}

/// What a drawing was drawn of. A copy of a canvas draws its own whole first.
#[derive(Default)]
struct Kept(Option<render::PlanKept>);

impl Clone for Kept {
    fn clone(&self) -> Self {
        Kept(None)
    }
}

/// What a room covers in plan, and whether it is bounded.
type RoomOutline = (Vec<P2>, bool);

/// A plan's drawing and triangles asked of a worker: what a view that moved shows next.
struct PlanJob {
    model: Arc<Model>,
    level: Id,
    view: View,
    ceiling: bool,
    /// The card's pipeline, to make the drawing's triangles for; none in the window drawn on the processor.
    pipeline: Option<Arc<crate::retained::Pipeline>>,
    look: crate::retained::Look,
    selected: Vec<Id>,
    hovered: Option<Id>,
}

struct PlanDone {
    model: Weak<Model>,
    level: Id,
    view: View,
    ceiling: bool,
    drawing: Arc<Drawing>,
    kept: render::PlanKept,
    made: Option<crate::retained::Made>,
}

fn plan_job(job: PlanJob, cancel: &crate::view_worker::Cancel) -> Option<PlanDone> {
    let PlanJob { model, level, view, ceiling, pipeline, look, selected, hovered } = job;
    // A view moved is drawn whole; what it is drawn of is kept for an edit to draw again from.
    let (drawing, kept) = render::draw_near_kept(&model, level, view, ceiling, None);
    let drawing = Arc::new(drawing);
    if cancel.cancelled() {
        return None;
    }
    let made = match &pipeline {
        Some(pipeline) => crate::retained::make(pipeline, Arc::clone(&drawing), look, &selected, hovered, &|| cancel.cancelled()),
        None => None,
    };
    if cancel.cancelled() {
        return None;
    }
    Some(PlanDone { model: Arc::downgrade(&model), level, view, ceiling, drawing, kept, made })
}

/// A copy of a canvas asks for its own.
#[derive(Default)]
struct PlanWork(Option<crate::view_worker::Latest<PlanJob, PlanDone>>);

impl Clone for PlanWork {
    fn clone(&self) -> Self {
        PlanWork::default()
    }
}

type PlanShot = (Weak<Model>, Id, View, bool, Arc<Drawing>);

impl PlanCache {
    pub(crate) fn drawing(&mut self, model: &Arc<Model>, level: Id, view: View, ceiling: bool) -> Arc<Drawing> {
        if let Some((m, id, v, up, drawing)) = &self.shown
            && m.ptr_eq(&Arc::downgrade(model))
            && *id == level
            && *v == view
            && *up == ceiling
        {
            return Arc::clone(drawing);
        }
        // Drawn again from the drawing shown where it is of the same view: what an edit changed, and what is near it.
        let (drawing, kept) = render::draw_near_kept(model, level, view, ceiling, self.kept.0.take());
        let drawing = Arc::new(drawing);
        self.kept = Kept(Some(kept));
        self.shown = Some((Arc::downgrade(model), level, view, ceiling, Arc::clone(&drawing)));
        drawing
    }

    /// The drawing to show of a view at `view` on a card: the last whole one, while a worker makes the one for `view`, so that moving never
    /// waits for a plan. Only what the view moved over waits: another level, or an edit, is made here, and shows at once. Without a
    /// `pipeline` (the window drawn on the processor) the worker makes the drawing alone.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn moving(
        &mut self,
        ctx: &egui::Context,
        model: &Arc<Model>,
        level: Id,
        view: View,
        ceiling: bool,
        pipeline: Option<&Arc<crate::retained::Pipeline>>,
        look: crate::retained::Look,
    ) -> Arc<Drawing> {
        // Whether it was idle first: then what it finished is all there is, and nothing can come after asking.
        let idle = !self.work.0.as_ref().is_some_and(crate::view_worker::Latest::busy);
        if let Some(done) = self.work.0.as_ref().and_then(crate::view_worker::Latest::take)
            && done.model.ptr_eq(&Arc::downgrade(model))
            && (done.level, done.ceiling) == (level, ceiling)
        {
            self.shown = Some((done.model, level, done.view, ceiling, done.drawing));
            self.kept = Kept(Some(done.kept));
            match done.made {
                Some(made) => self.retained.adopt(made),
                None => self.retained = Default::default(),
            }
        }
        let Some(drawing) = self
            .shown
            .as_ref()
            .filter(|(m, id, _, up, _)| m.ptr_eq(&Arc::downgrade(model)) && *id == level && *up == ceiling)
            .map(|(.., drawing)| Arc::clone(drawing))
        else {
            return self.drawing(model, level, view, ceiling);
        };
        if drawing.view == view {
            return drawing;
        }
        // One at a time, each for where the view is when it starts: a view that never stops still gets drawings.
        let wake = ctx.clone();
        let worker = self.work.0.get_or_insert_with(|| crate::view_worker::Latest::new(plan_job, move || wake.request_repaint()));
        if worker.take_error().is_some() {
            return self.drawing(model, level, view, ceiling);
        }
        if idle {
            let (selected, hovered) = self.retained.tints();
            worker.request(PlanJob {
                model: Arc::clone(model),
                level,
                view,
                ceiling,
                pipeline: pipeline.map(Arc::clone),
                look,
                selected,
                hovered,
            });
        }
        if worker.start().is_err() {
            return self.drawing(model, level, view, ceiling);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        drawing
    }

    /// Whether a worker is making the next drawing.
    pub(crate) fn busy(&self) -> bool {
        self.work.0.as_ref().is_some_and(crate::view_worker::Latest::busy)
    }

    /// The drawing shown now.
    #[cfg(test)]
    pub(crate) fn shown_drawing(&self) -> Option<Arc<Drawing>> {
        self.shown.as_ref().map(|(.., drawing)| Arc::clone(drawing))
    }

    /// What the rooms among `ids` cover, each found once for a model, however many frames it stays lit. Those not known yet are found
    /// together, as finding a level's loops is what costs, and it is the same for all its rooms.
    pub(crate) fn room_outlines(&mut self, model: &Arc<Model>, ids: &[Id]) -> &HashMap<Id, RoomOutline> {
        if !self.outlines.as_ref().is_some_and(|(m, _)| m.ptr_eq(&Arc::downgrade(model))) {
            self.outlines = Some((Arc::downgrade(model), HashMap::new()));
        }
        let known = &mut self.outlines.get_or_insert_with(Default::default).1;
        // The level's lines are found only for a room whose outline isn't kept: with a wall selected or hovered, a tower's
        // storey found them at every frame, 46 ms.
        let mut rooms = None;
        for id in ids {
            if !known.contains_key(id)
                && let Some(Element::Room(r)) = model.elements.get(*id)
            {
                let rooms = rooms.get_or_insert_with(|| bimcraft_core::rooms::Rooms::new(model));
                known.insert(*id, rooms.outline(r));
            }
        }
        known
    }

    /// Leaving the plans: nothing more is made, and what was is let go.
    pub(crate) fn suspend(&mut self) {
        self.work = PlanWork::default();
        self.kept = Kept(None);
    }

    /// The pictures drawing `d` holds, in order, loaded once for as long as it is the one shown.
    pub(crate) fn pictures(&mut self, ctx: &egui::Context, d: &Arc<Drawing>) -> Vec<TextureId> {
        if !matches!(&self.pictures, Some((shown, _)) if shown.ptr_eq(&Arc::downgrade(d))) {
            let loaded = d
                .prims
                .iter()
                .filter_map(|p| match p {
                    Prim::Image { width, height, rgba, .. } => {
                        let pixels = ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], rgba);
                        Some(ctx.load_texture("plan picture", pixels, TextureOptions::NEAREST))
                    }
                    _ => None,
                })
                .collect();
            self.pictures = Some((Arc::downgrade(d), loaded));
        }
        self.pictures.as_ref().map(|(_, t)| t.iter().map(TextureHandle::id).collect()).unwrap_or_default()
    }
}

/// The drawing shown, and where it lies on a canvas at a view that may have moved on from it: what's under a pixel of the canvas is
/// what the drawing shows there.
pub(crate) struct Shown {
    drawing: Arc<Drawing>,
    /// Where the drawing's own pixels go.
    pub(crate) place: Place,
    /// Its top left, from the canvas's.
    offset: Vec2,
}

impl Shown {
    pub(crate) fn new(drawing: Arc<Drawing>, view: View, origin: Pos2) -> Shown {
        let (k, offset) = if drawing.view == view {
            (1.0, Vec2::ZERO)
        } else {
            let (x, y) = view.px(drawing.view.mm((0.0, 0.0)));
            ((view.scale / drawing.view.scale) as f32, vec2(x, y))
        };
        Shown { drawing, place: Place { k, ..Place::at(origin + offset) }, offset }
    }

    fn own(&self, (x, y): (f32, f32)) -> (f32, f32) {
        ((x - self.offset.x) / self.place.k, (y - self.offset.y) / self.place.k)
    }

    fn pick(&self, at: (f32, f32), tol: f32) -> Option<Id> {
        self.drawing.pick_all_kept(self.own(at), tol / self.place.k).first().copied()
    }

    pub(crate) fn pick_all(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.drawing.pick_all_kept(self.own(at), tol / self.place.k)
    }

    /// [`Shown::pick_all`] with what links build too: what a dimension may measure to.
    pub(crate) fn pick_all_measured(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.drawing.pick_all_measured_kept(self.own(at), tol / self.place.k)
    }

    fn in_box(&self, a: (f32, f32), b: (f32, f32), crossing: bool) -> Vec<Id> {
        self.drawing.in_box(self.own(a), self.own(b), crossing)
    }
}

impl std::ops::Deref for Shown {
    type Target = Drawing;
    fn deref(&self) -> &Drawing {
        &self.drawing
    }
}

/// What an alignment service was built from: the level, the model's counters and address, and so the model it is for.
struct AlignmentCache {
    level: Id,
    next_id: Id,
    len: usize,
    at: usize,
    service: bimcraft_core::alignment::AlignmentGuideService,
}

pub struct Canvas {
    pub(crate) drawing: PlanCache,
    cams: BTreeMap<Id, Camera>,
    /// How far each view is turned on screen, degrees counter-clockwise: a plan oriented to true north
    /// (`render::view_angle`); none, not turned.
    turns: BTreeMap<Id, f64>,
    /// Where the plan was last shown, in points.
    pub(crate) rect: Rect,
    /// How much of its height the cards floating over the view (its tabs at the top, its view control bar at the foot) take
    /// between them, points: a view is fitted into the rest.
    pub(crate) room: f32,
    /// The level shown last.
    level: Option<Id>,
    /// The model point under the cursor.
    pub cursor: Option<P2>,
    /// The pointer this frame, in points on the screen, and the typed angle last seen with the base it was typed from
    /// and the pointer it was typed at: a typed angle is the direction until the pointer moves off that spot, and mirrors
    /// into its other quadrants after.
    pointer: Cell<Option<Pos2>>,
    typed_angle: RefCell<Option<(String, P2, Pos2)>>,
    /// The model point a middle-button drag holds under the cursor.
    grab: Option<P2>,
    drag: Option<Drag>,
    /// What's under the cursor, as `Drawing::pick_all` orders it, and how far Tab has gone.
    pub(crate) under: Vec<Id>,
    cycle: usize,
    /// A crop region's grip being dragged: the view, and which edge (see [`grips`]).
    crop_drag: Option<(Id, usize)>,
    /// A callout's boundary grip being dragged: the callout, and which edge.
    callout_drag: Option<(Id, usize)>,
    /// The callout whose mark is being dragged.
    callout_mark_drag: Option<Id>,
    /// A selected wall's end being dragged: the wall, and whether it's its start.
    grip: Option<(Id, bool)>,
    /// A part of the selected section or elevation being dragged in plan: the view, the part (its line, an end, its far
    /// clip) and the model point it was taken at.
    view_grip: Option<(Id, bimcraft_core::elevation::Part, P2)>,
    /// A selected stair's grip being dragged: the stair, and which.
    pub(crate) stair_grip: Option<(Id, bimcraft_core::stairs::Grip)>,
    /// A part of the selected stair picked on its own (a flight, a landing): the stair, and which part
    /// (`stairs::stair_parts`).
    pub(crate) stair_part: Option<(Id, usize)>,
    /// The flight or landing of the ramp selected picked on its own, by Tab or a click on it (`ramps::pieces`).
    pub(crate) ramp_part: Option<(Id, usize)>,
    /// A selected level's end being dragged in a section or an elevation: the level, and whether
    /// it's its far end.
    level_grip: Option<(Id, bool)>,
    /// A selected framing system's box grip being dragged: the system, and which grip (4 corners, then 4 sides).
    framing_grip: Option<(Id, usize)>,
    /// Where the primary button last went down on a view, and when.
    press: Option<(Pos2, f64)>,
    /// The primary button's release this frame: where it went down, and whether it came up within
    /// [`QUICK`] of that, so it was a click whatever the hand did between.
    lifted: Option<(Pos2, bool)>,
    /// The frame (its input's time) in which a floating view was made the active one by a press or the wheel over it
    /// ([`BimApp::wake_floating`]): that press and that wheel are the view's, though its widget is a frame too new to have
    /// been hit by them.
    woke: Option<f64>,
    /// The selection a drag from an element replaced, for a drag that turns out a click.
    prior: Option<Vec<Id>>,
    /// What the last point a tool previewed snapped to this frame, if one did.
    pub(crate) found: Cell<Option<Found>>,
    /// Where the last inference badge was drawn this frame, for the live reading to keep off it.
    badge: Cell<Option<Rect>>,
    /// The marked snap references of each view (Archicad's), and the ring filling on the one under the pointer.
    pub(crate) pins: RefCell<crate::guide_refs::Pins>,
    /// The ring filling on the target under the pointer (pub(crate) for the screenshots and tests to stage a frame).
    pub(crate) dwell: Cell<Option<crate::guide_refs::Dwell>>,
    /// Where the ring is drawn this frame, and how much of it: the plan is painted over the preview, so the ring
    /// waits for the pass after it.
    dwell_view: Cell<Option<(Pos2, f32)>>,
    /// Where a mark was just made, and the element it is of: until the pointer leaves that element (or moves off a place
    /// that is not one), the ring must not take the mark back.
    dwell_quiet: Cell<Option<(Option<Id>, Pos2)>>,
    /// The wall face `Tab` chose under the pointer: the snap and the ring take that line while the pointer stays on that
    /// wall, even at its ends, where an end would otherwise win.
    pub(crate) wall_face: Option<(Id, Face)>,
    /// The elements the plan's picking found under the pointer this frame: what `Q` may mark.
    pub(crate) under_cursor: Vec<Id>,
    /// The wall face or centre line the chain started on: its direction and its collinear extension are passive guides.
    pub(crate) start_edge: Option<bimcraft_core::alignment::GuideSource>,
    /// The frame's time, for the dwell.
    pub(crate) now: Cell<f64>,
    /// The guide the last frame held, so leaving it takes 12 px, not 8.
    last_align: Cell<Option<AlignmentAxis>>,
    /// The tool and view the pins belong to: a change clears them.
    pin_tool: Option<std::mem::Discriminant<Tool>>,
    pin_view: Option<Id>,
    /// The cached alignment service (see [`AlignmentCache`]). A command gives the
    /// session a model of its own to change while the history keeps the one before, so a moved element, an undo and a redo
    /// change the address though they change neither count. shortcut: an address freed and taken again by a model of the same
    /// counts would hold stale guides until the next command; a revision counter on the model would close that.
    alignment_cache: RefCell<Option<AlignmentCache>>,
}

impl Default for Canvas {
    fn default() -> Canvas {
        Canvas {
            drawing: PlanCache::default(),
            cams: BTreeMap::new(),
            turns: BTreeMap::new(),
            rect: Rect::ZERO,
            room: 0.0,
            level: None,
            cursor: None,
            pointer: Cell::new(None),
            typed_angle: RefCell::new(None),
            grab: None,
            drag: None,
            under: Vec::new(),
            cycle: 0,
            crop_drag: None,
            callout_drag: None,
            callout_mark_drag: None,
            grip: None,
            view_grip: None,
            stair_grip: None,
            stair_part: None,
            ramp_part: None,
            level_grip: None,
            framing_grip: None,
            press: None,
            lifted: None,
            woke: None,
            prior: None,
            found: Cell::new(None),
            badge: Cell::new(None),
            pins: RefCell::new(crate::guide_refs::Pins::default()),
            dwell: Cell::new(None),
            dwell_view: Cell::new(None),
            dwell_quiet: Cell::new(None),
            wall_face: None,
            under_cursor: Vec::new(),
            start_edge: None,
            now: Cell::new(0.0),
            last_align: Cell::new(None),
            pin_tool: None,
            pin_view: None,
            alignment_cache: RefCell::new(None),
        }
    }
}

impl Canvas {
    /// The marks, the face `Tab` chose and the held guide belong to the command being drawn: clearing them together
    /// keeps a stale hysteresis or dwell from surviving a finish, an undo or an Escape.
    pub(crate) fn guides_reset(&mut self) {
        self.pins.borrow_mut().clear();
        self.start_edge = None;
        self.wall_face = None;
        self.last_align.set(None);
        self.dwell.set(None);
    }

    /// The typed angle's place is forgotten: the same number typed again later is the direction until its own pointer is
    /// swept, not one from the last session's.
    pub(crate) fn forget_typed_angle(&self) {
        self.typed_angle.borrow_mut().take();
    }

    /// View `level` (a plan's key, a section or an elevation) as it was last shown: its zoom, its middle and its size.
    pub(crate) fn view(&self, level: Id) -> Option<View> {
        let c = self.cams.get(&level)?;
        Some(View {
            angle: self.turns.get(&level).copied().unwrap_or(0.0),
            scale: c.scale,
            cx: c.cx,
            cy: c.cy,
            width: self.rect.width().max(1.0) as u32,
            height: self.rect.height().max(1.0) as u32,
        })
    }

    /// Shows view `level` with its middle at `cx`, `cy` and `scale` pixels a millimetre: following someone in Co-Work.
    pub(crate) fn set_view(&mut self, level: Id, cx: f64, cy: f64, scale: f64) {
        self.cams.insert(level, Camera { scale, cx, cy });
    }

    /// Where model point `p` shows on screen.
    pub fn screen(&self, p: P2) -> Pos2 {
        match self.level.and_then(|l| self.view(l)) {
            Some(v) => self.rect.min + Vec2::from(v.px(p)),
            None => self.rect.center(),
        }
    }

    /// Whether the cursor was over the plan last frame.
    pub fn hovering(&self) -> bool {
        self.cursor.is_some()
    }

    /// The model point the selection was taken by, while it is being dragged to move it.
    pub(crate) fn moving_from(&self) -> Option<P2> {
        match self.drag {
            Some(Drag::Move { base, .. }) => Some(base),
            _ => None,
        }
    }

    /// Where the primary button went down, if it came up this frame within [`QUICK`] of that: a
    /// click, whatever the hand did between, and no drag it began is to be finished.
    pub(crate) fn quick_press(&self) -> Option<Pos2> {
        self.lifted.filter(|(_, quick)| *quick).map(|(at, _)| at)
    }

    /// A copy for a view drawn as it is, not the active one: its cameras, and nothing a hand is doing (a press, a
    /// release, a drag, a grip), which is the active view's.
    pub(crate) fn at_rest(&self) -> Canvas {
        Canvas {
            drawing: self.drawing.clone(),
            cams: self.cams.clone(),
            turns: self.turns.clone(),
            rect: self.rect,
            room: self.room,
            level: self.level,
            under: self.under.clone(),
            ..Canvas::default()
        }
    }

    /// Whether the primary button came up quickly this frame ([`Canvas::quick_press`]).
    pub(crate) fn quick(&self) -> bool {
        self.quick_press().is_some()
    }

    /// Note this frame's primary press or release over a view's `response`: where it went down and
    /// when, and on a release, whether it came up within [`QUICK`].
    pub(crate) fn track(&mut self, ui: &Ui, response: &Response) {
        let (pressed, released, now) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.time));
        if pressed && response.is_pointer_button_down_on() {
            self.press = ui.input(|i| i.pointer.press_origin()).map(|at| (at, now));
        } else if pressed && self.woken(ui) {
            // A press and its release in one frame leave egui no origin: where the pointer pressed is.
            self.press = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).map(|at| (at, now));
        }
        self.lifted = if released { self.press.take().map(|(at, began)| (at, now - began <= QUICK)) } else { None };
    }

    /// A floating view was made the active one this frame by the hand over it: what it did there is the view's.
    pub(crate) fn wake(&mut self, ui: &Ui) {
        self.woke = Some(ui.input(|i| i.time));
    }

    /// Whether this frame is the one a floating view was made the active one in, by a press or the wheel over it.
    pub(crate) fn woken(&self, ui: &Ui) -> bool {
        self.woke.is_some_and(|t| t == ui.input(|i| i.time))
    }

    /// Show the rectangle `lo` to `hi` (mm) of view `level`, with room round it, zoomed no closer than a 2 m square fills it.
    pub fn show(&mut self, level: Id, lo: P2, hi: P2) {
        let (w, h) = if self.rect.width() > 1.0 { (f64::from(self.rect.width()), f64::from(self.rect.height())) } else { (800.0, 600.0) };
        let (dx, dy) = ((hi.0 - lo.0).max(2000.0), (hi.1 - lo.1).max(2000.0));
        let scale = (0.7 * (w / dx).min(h / dy)).clamp(SCALE.0, SCALE.1);
        let (cx, cy) = ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0);
        if scale.is_finite() && cx.is_finite() && cy.is_finite() {
            self.cams.insert(level, Camera { scale, cx: cx.clamp(-MAX_COORD, MAX_COORD), cy: cy.clamp(-MAX_COORD, MAX_COORD) });
        }
    }

    #[cfg(test)]
    pub(crate) fn current_view(&self, id: Id) -> Option<View> {
        self.view(id)
    }

    /// Worker-computed initial framing, installed only if navigation has not supplied one.
    pub(crate) fn has_view(&self, id: Id) -> bool {
        self.cams.contains_key(&id)
    }

    pub(crate) fn fitted(&mut self, id: Id, view: View) {
        self.cams.entry(id).or_insert(Camera { scale: view.scale, cx: view.cx, cy: view.cy });
    }

    /// Show all of `level` again, the next time it's drawn.
    pub fn fit(&mut self, level: Id) {
        self.cams.remove(&level);
    }

    /// View `id` (a plan's level, a section or an elevation) in `rect`, fitted by `fit` the first
    /// time it shows: the wheel zooms about the cursor and the middle button pans. The view, and the
    /// cursor's pixel in it while it's over it.
    pub(crate) fn navigate(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        id: Id,
        fit: impl FnOnce(u32, u32) -> View,
    ) -> Option<(View, Option<(f32, f32)>)> {
        self.track(ui, response);
        self.rect = rect;
        self.level = Some(id);
        self.cams.entry(id).or_insert_with(|| {
            // Clear of the cards floating over its top and foot, which take as much of each.
            let v = fit(rect.width().max(1.0) as u32, (rect.height() - self.room).max(1.0) as u32);
            Camera { scale: v.scale, cx: v.cx, cy: v.cy }
        });
        let woken = self.woken(ui);
        let (hover, wheel, pinch, middle) = ui.input(|i| {
            (
                i.pointer.hover_pos().filter(|at| response.hovered() || (woken && rect.contains(*at))),
                i.smooth_scroll_delta.y,
                i.zoom_delta(),
                (i.pointer.button_pressed(PointerButton::Middle), i.pointer.button_down(PointerButton::Middle)),
            )
        });
        if let (Some(at), Some(v)) = (hover, self.view(id)) {
            let at = at - rect.min;
            // A wheel notch (about 50 points) zooms by a fifth.
            let factor = (f64::from(wheel) * 0.004).exp() * f64::from(pinch);
            if factor.is_finite() && factor != 1.0 {
                self.hold(id, v.mm(at.into()), at, v.scale * factor.clamp(0.2, 5.0));
            }
            if middle.0 {
                self.grab = Some(v.mm(at.into()));
            }
        }
        match (self.grab, ui.input(|i| i.pointer.hover_pos()), self.view(id)) {
            (Some(g), Some(at), Some(v)) if middle.1 => self.hold(id, g, at - rect.min, v.scale),
            _ => self.grab = None,
        }
        Some((self.view(id)?, hover.map(|p| (p.x - rect.min.x, p.y - rect.min.y))))
    }

    /// View `id` moved `dx` mm along, to keep what's on screen in place when its coordinates move
    /// under it (a section's start moving along its line).
    pub(crate) fn slide(&mut self, id: Id, dx: f64) {
        if let Some(c) = self.cams.get_mut(&id) {
            c.cx += dx;
        }
    }

    /// Model point `p` in the middle of view `id`, at the zoom it has: where the minimap is clicked or dragged to.
    pub(crate) fn centre(&mut self, id: Id, p: P2) {
        if let Some(v) = self.view(id) {
            self.hold(id, p, self.rect.size() / 2.0, v.scale);
        }
    }

    /// Zoom by `factor` about the middle of the view.
    pub(crate) fn zoom(&mut self, level: Id, factor: f64) {
        if let Some(v) = self.view(level) {
            let mid = self.rect.size() / 2.0;
            self.hold(level, v.mm(mid.into()), mid, v.scale * factor);
        }
    }

    /// How far view `id` is turned on screen, degrees counter-clockwise: what its plan's orientation says, each frame.
    pub(crate) fn turn(&mut self, id: Id, angle: f64) {
        if angle == 0.0 {
            self.turns.remove(&id);
        } else if angle.is_finite() {
            self.turns.insert(id, angle);
        }
    }

    /// Keep model point `p` at pixel `at` (canvas coordinates) with `scale` px per mm.
    fn hold(&mut self, level: Id, p: P2, at: Vec2, scale: f64) {
        let scale = scale.clamp(SCALE.0, SCALE.1);
        // Where pixel `at` is from the middle, mm, turned back as the view is turned: the middle is `p` less that.
        let (w, h) = (f64::from(self.rect.width()), f64::from(self.rect.height()));
        let (mut dx, mut dy) = ((f64::from(at.x) - w / 2.0) / scale, -(f64::from(at.y) - h / 2.0) / scale);
        if let Some(&angle) = self.turns.get(&level) {
            let (sin, cos) = angle.to_radians().sin_cos();
            (dx, dy) = (dx * cos + dy * sin, -dx * sin + dy * cos);
        }
        let cx = (p.0 - dx).clamp(-MAX_COORD, MAX_COORD);
        let cy = (p.1 - dy).clamp(-MAX_COORD, MAX_COORD);
        if cx.is_finite() && cy.is_finite() {
            self.cams.insert(level, Camera { scale, cx, cy });
        }
    }
}

/// A drawing's colour on screen: as drawn, or in the dark theme with its lightness turned over,
/// so ink reads light on a dark ground and the grid stays blue. Its paper is the user's canvas colour when there is one.
pub(crate) fn color(c: Rgb) -> Color32 {
    if let Some(ground) = crate::style::canvas_ground().filter(|_| c == render::PAPER) {
        return ground;
    }
    if !crate::style::canvas_dark() {
        return Color32::from_rgb(c.0, c.1, c.2);
    }
    let (r, g, b) = (i32::from(c.0), i32::from(c.1), i32::from(c.2));
    let shift = 255 - r.max(g).max(b) - r.min(g).min(b);
    let over = |v: i32| (26 + (v + shift).clamp(0, 255) * 206 / 255) as u8;
    Color32::from_rgb(over(r), over(g), over(b))
}

/// Whether a ring turns one way all round.
fn convex(r: &[(f32, f32)]) -> bool {
    let n = r.len();
    let turns: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b, c) = (r[i], r[(i + 1) % n], r[(i + 2) % n]);
            (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
        })
        .filter(|t| t.abs() > 1e-3)
        .collect();
    turns.iter().all(|t| *t > 0.0) || turns.iter().all(|t| *t < 0.0)
}

pub(crate) fn pos(origin: Pos2, (x, y): (f32, f32)) -> Pos2 {
    origin + vec2(x, y)
}

/// Where a drawing's pixels go on screen: its (0, 0) at `origin`, `k` screen px a drawing px (a
/// sheet is drawn at paper density, and scaled as its view zooms). On `paper`, its colours stay
/// as drawn in either theme.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub origin: Pos2,
    pub k: f32,
    pub paper: bool,
    /// What of the drawing is left out: a note being written, which its editor draws.
    pub hide: Option<Id>,
}

impl Place {
    pub(crate) fn at(origin: Pos2) -> Place {
        Place { origin, k: 1.0, paper: false, hide: None }
    }
    pub(crate) fn pos(self, (x, y): (f32, f32)) -> Pos2 {
        self.origin + vec2(x, y) * self.k
    }
}

/// How many screen pixels wide a line `width` px wide in a drawing shown `k` times its size draws: as wide as its pen
/// on the paper the view stands for, at least a pixel, so a hairline (0) is one at any zoom; with Thin Lines, one.
pub(crate) fn on_screen(width: f32, k: f32, thin: bool) -> f32 {
    if thin { 1.0 } else { (width * k).max(1.0) }
}

/// The display list, with the selected and hovered elements in the accent colours, but for what `at` leaves out; with
/// `thin`, every line one pixel wide. Its pictures are `pictures`, in order.
pub(crate) fn paint(p: &Painter, at: Place, d: &Drawing, selected: &[Id], hovered: Option<Id>, thin: bool, pictures: &[TextureId]) {
    paint_to(
        &mut |shape| {
            p.add(shape);
        },
        p.clip_rect(),
        at,
        d,
        selected,
        hovered,
        thin,
        pictures,
    );
}

/// Whether `prim` draws nothing inside `clip`, however it is drawn: all of it, past its widest line, to one side.
fn outside(prim: &Prim, at: Place, thin: bool, clip: Rect) -> bool {
    let (mut lo, mut hi) = (Pos2::new(f32::INFINITY, f32::INFINITY), Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY));
    let mut grow = |q: &(f32, f32)| {
        let q = at.pos(*q);
        (lo, hi) = (lo.min(q), hi.max(q));
    };
    // A mitred corner reaches past its line by some widths, and the edge is feathered: more than either could ever take.
    let margin = match prim {
        Prim::Fill { rings, .. } => {
            rings.iter().flatten().for_each(&mut grow);
            4.0
        }
        Prim::Line { pts, width, .. } => {
            pts.iter().for_each(&mut grow);
            on_screen(*width, at.k, thin) * 8.0 + 4.0
        }
        // A picture's place has more to it; it is few, and drawn.
        Prim::Text { fallback, .. } => return fallback.iter().all(|p| outside(p, at, thin, clip)),
        Prim::Image { .. } => return false,
    };
    // Comparisons a number that isn't finite fails say nothing is outside.
    hi.x + margin < clip.min.x || lo.x - margin > clip.max.x || hi.y + margin < clip.min.y || lo.y - margin > clip.max.y
}

/// [`paint`], its shapes handed to `out`, those that can't reach `clip` left out.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_to(
    out: &mut dyn FnMut(Shape),
    clip: Rect,
    at: Place,
    d: &Drawing,
    selected: &[Id],
    hovered: Option<Id>,
    thin: bool,
    pictures: &[TextureId],
) {
    let mut pictures = pictures.iter();
    // Looked up for each primitive: not searched through.
    let set: HashSet<Id> = selected.iter().copied().collect();
    for ((prim, owner), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
        paint_prim(out, clip, at, (prim, *owner, *part), &set, hovered, thin, &mut pictures);
    }
}

/// One primitive of a drawing, as [`paint`] draws it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_prim(
    out: &mut dyn FnMut(Shape),
    clip: Rect,
    at: Place,
    (prim, owner, part): (&Prim, Option<Id>, render::Part),
    selected: &HashSet<Id>,
    hovered: Option<Id>,
    thin: bool,
    pictures: &mut std::slice::Iter<TextureId>,
) {
    if let Prim::Text { fallback, .. } = prim {
        for p in fallback {
            paint_prim(out, clip, at, (p, owner, part), selected, hovered, thin, pictures);
        }
        return;
    }
    let color = |c: Rgb| if at.paper { Color32::from_rgb(c.0, c.1, c.2) } else { color(c) };
    if owner.is_some() && owner == at.hide {
        return;
    }
    if outside(prim, at, thin, clip) {
        return;
    }
    let accent = match owner {
        // A picture keeps its colours, a tint over it lighting it (`image_frames`): lit line by line, a page would read as ink.
        _ if part == render::Part::Picture => None,
        Some(id) if selected.contains(&id) => Some((lit_pal(at.paper).accent, lit_pal(at.paper).select_fill)),
        Some(id) if Some(id) == hovered => Some((lit_pal(at.paper).hover, lit_pal(at.paper).hover_fill)),
        _ => None,
    };
    match prim {
        Prim::Text { .. } => {}
        // What a placed image or PDF fills (its letters, mostly): by the non-zero rule, every edge feathered, so a stroke thinner
        // than a pixel (a serif letter's bars at a plan's zoom) shades the pixels it crosses rather than missing them all.
        Prim::Fill { rings, color: c } if part == render::Part::Picture => {
            let fill = color(*c);
            let mut mesh = Mesh::default();
            for tri in letter(rings).iter() {
                let first = mesh.vertices.len() as u32;
                for q in tri {
                    mesh.colored_vertex(at.pos(*q), fill);
                }
                mesh.add_triangle(first, first + 1, first + 2);
            }
            feather(&mut mesh, rings, at, fill);
            out(Shape::mesh(mesh));
        }
        // Notes and compound pattern glyphs use the non-zero fill rule, preserving counters and overlapping contours.
        // Single-contour fills (including dots) keep their ordinary polygon rendering below.
        Prim::Fill { rings, color: c } if part == render::Part::Text || (part == render::Part::LinePattern && rings.len() > 1) => {
            let fill = accent.map_or(color(*c), |a| a.0);
            let mut mesh = Mesh::default();
            for tri in letter(rings).iter() {
                let first = mesh.vertices.len() as u32;
                for q in tri {
                    mesh.colored_vertex(at.pos(*q), fill);
                }
                mesh.add_triangle(first, first + 1, first + 2);
            }
            out(Shape::mesh(mesh));
            for r in rings {
                out(Shape::closed_line(r.iter().map(|q| at.pos(*q)).collect(), Stroke::new(0.5, fill)));
            }
        }
        // Ordinary fills are convex rings or independent polygons, triangulated without seams.
        Prim::Fill { rings, color: c } => {
            let fill = accent.map_or(color(*c), |a| a.1);
            match rings.as_slice() {
                [r] if convex(r) => {
                    out(Shape::convex_polygon(r.iter().map(|q| at.pos(*q)).collect(), fill, Stroke::NONE));
                }
                _ => {
                    let mut mesh = Mesh::default();
                    for r in rings {
                        let ring: Vec<P2> = r.iter().map(|q| P2(f64::from(q.0), f64::from(q.1))).collect();
                        let first = mesh.vertices.len() as u32;
                        for q in r {
                            mesh.colored_vertex(at.pos(*q), fill);
                        }
                        for [a, b, c] in geom::triangulate(&ring) {
                            mesh.add_triangle(first + a as u32, first + b as u32, first + c as u32);
                        }
                    }
                    out(Shape::mesh(mesh));
                }
            }
        }
        Prim::Image { at: corner, width, height, ink, angle, .. } => {
            if let Some(texture) = pictures.next() {
                // On a dark canvas a plan's picture (a scan's) is dimmed, so the ink lightened over it still reads; a sheet's
                // paper stays white, and so does a scan the view fills with a colour of its own, which is ink itself.
                let plain = if !at.paper && !*ink && crate::style::canvas_dark() { Color32::from_gray(120) } else { Color32::WHITE };
                let tint = accent.map_or(plain, |a| a.1);
                let (w, h) = (*width as f32, *height as f32);
                let (sin, cos) = if angle.is_finite() { angle.sin_cos() } else { (0.0, 1.0) };
                let middle = (corner.0 + w / 2.0, corner.1 + h / 2.0);
                let turn = |(x, y): (f32, f32)| {
                    let (dx, dy) = (x - middle.0, y - middle.1);
                    (middle.0 + dx * cos - dy * sin, middle.1 + dx * sin + dy * cos)
                };
                let local = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)];
                let uv = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
                let mut mesh = Mesh { texture_id: *texture, ..Default::default() };
                for ((x, y), (u, v)) in local.iter().zip(uv) {
                    let (x, y) = turn((corner.0 + x, corner.1 + y));
                    mesh.vertices.push(egui::epaint::Vertex { pos: at.pos((x, y)), uv: pos2(u, v), color: tint });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(2, 1, 3);
                out(Shape::mesh(mesh));
            }
        }
        Prim::Line { pts, width, color: c, dash, closed } => {
            let stroke = Stroke::new(on_screen(*width, at.k, thin), accent.map_or(color(*c), |a| a.0));
            let mut pts: Vec<Pos2> = pts.iter().map(|q| at.pos(*q)).collect();
            match dash {
                Some(dash) => {
                    // A dashed ring: its closing side too.
                    if *closed {
                        pts.extend(pts.first().copied());
                    }
                    // Its on and off lengths, as big as its width is drawn.
                    let k = at.k.max(f32::EPSILON);
                    let on: Vec<f32> = dash.iter().step_by(2).map(|x| x * k).collect();
                    let off: Vec<f32> = dash.iter().skip(1).step_by(2).map(|x| x * k).collect();
                    Shape::dashed_line_with_offset(&pts, stroke, &on, &off, 0.0).into_iter().for_each(&mut *out);
                }
                None if *closed => {
                    out(Shape::closed_line(pts, stroke));
                }
                None => {
                    out(Shape::line(pts, stroke));
                }
            }
        }
    }
}

/// How far an edge's feather reaches each side of it, points: a pixel across in all, as egui feathers what it fills itself.
const FEATHER: f32 = 0.5;

/// Each edge of `rings` (wound for the non-zero rule, its holes the other way), as `at` places them, given a strip from
/// [`FEATHER`] inside it in `fill` to as far outside it clear: what a mesh, which egui doesn't feather, needs to shade an edge as
/// much as it covers a pixel. The fill is on the same side of every edge, the side its largest ring winds round.
fn feather(mesh: &mut Mesh, rings: &[Vec<(f32, f32)>], at: Place, fill: Color32) {
    let area = |r: &[(f32, f32)]| (0..r.len()).map(|i| r[i].0 * r[(i + 1) % r.len()].1 - r[(i + 1) % r.len()].0 * r[i].1).sum::<f32>();
    let Some(s) = rings.iter().map(|r| area(r)).max_by(|a, b| a.abs().total_cmp(&b.abs())).map(f32::signum) else { return };
    for r in rings.iter().filter(|r| r.len() >= 2) {
        for i in 0..r.len() {
            let (a, b) = (at.pos(r[i]), at.pos(r[(i + 1) % r.len()]));
            let d = b - a;
            let len = d.length();
            if len.is_nan() || len <= 1e-4 {
                continue;
            }
            // Away from the fill: the fill is to the left of an edge of a ring that winds positively.
            let away = vec2(d.y, -d.x) / len * s * FEATHER;
            let first = mesh.vertices.len() as u32;
            mesh.colored_vertex(a - away, fill);
            mesh.colored_vertex(b - away, fill);
            mesh.colored_vertex(b + away, Color32::TRANSPARENT);
            mesh.colored_vertex(a + away, Color32::TRANSPARENT);
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
    }
}

type Triangles = std::sync::Arc<Vec<[(f32, f32); 3]>>;

/// The triangles that fill a letter's rings, kept for the frames that draw it again (hover, selection, the caret).
fn letter(rings: &[Vec<(f32, f32)>]) -> Triangles {
    use std::hash::{Hash, Hasher};
    thread_local! {
        static KEPT: std::cell::RefCell<std::collections::HashMap<u64, Triangles>> = Default::default();
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for r in rings {
        r.len().hash(&mut h);
        for q in r {
            (q.0.to_bits(), q.1.to_bits()).hash(&mut h);
        }
    }
    let key = h.finish();
    if let Some(t) = KEPT.with(|k| k.borrow().get(&key).cloned()) {
        return t;
    }
    let t: Triangles = std::sync::Arc::new(bimcraft_core::text::triangles(rings));
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        if k.len() > 50_000 {
            k.clear();
        }
        k.insert(key, t.clone());
    });
    t
}

/// Edit Group's plan: everything washed with the paper's colour, so it reads greyed, and the primitives of `keep` drawn again
/// over the wash as they are (`selected` and `hovered` lit as ever).
#[allow(clippy::too_many_arguments)]
fn grey_outside(p: &Painter, rect: Rect, at: Place, d: &Drawing, keep: &HashSet<Id>, selected: &[Id], hovered: Option<Id>, thin: bool) {
    p.rect_filled(rect, 0.0, color(render::PAPER).gamma_multiply(GREYED));
    let set: HashSet<Id> = selected.iter().copied().collect();
    let clip = p.clip_rect();
    let mut out = |shape| {
        p.add(shape);
    };
    for ((prim, owner), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
        // A picture (a scan's) isn't drawn again: none is a group's.
        if owner.is_some_and(|o| keep.contains(&o)) && !matches!(prim, Prim::Image { .. }) {
            paint_prim(&mut out, clip, at, (prim, *owner, *part), &set, hovered, thin, &mut [].iter());
        }
    }
}

/// The primitives of `ids` drawn again in the hover colour: a hovered group's members, which the drawing doesn't own as the group.
fn paint_hovered(p: &Painter, at: Place, d: &Drawing, ids: &HashSet<Id>, thin: bool) {
    if ids.is_empty() {
        return;
    }
    let clip = p.clip_rect();
    let none = HashSet::new();
    let mut out = |shape| {
        p.add(shape);
    };
    for ((prim, owner), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
        if owner.is_some_and(|o| ids.contains(&o)) && !matches!(prim, Prim::Image { .. }) {
            paint_prim(&mut out, clip, at, (prim, *owner, *part), &none, *owner, thin, &mut [].iter());
        }
    }
}

/// How much of the paper's colour Edit Group washes the rest of a plan with: enough to read as greyed, not gone.
const GREYED: f32 = 0.72;

/// A dashed frame round the members of each group among `lit` (the first `hovered` of them hovered, the rest selected), and a
/// cross at its origin.
fn group_frames(p: &Painter, m: &Model, d: &Shown, lit: &[Id], hovered: usize) {
    for (i, id) in lit.iter().enumerate() {
        let Some(inst) = m.elements.get(*id).and_then(bimcraft_core::groups::instance) else { continue };
        let members: HashSet<Id> = bimcraft_core::groups::members(m, *id).into_iter().collect();
        let mut lo = Pos2::new(f32::INFINITY, f32::INFINITY);
        let mut hi = Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut take = |q: &(f32, f32)| {
            let q = d.place.pos(*q);
            (lo, hi) = (lo.min(q), hi.max(q));
        };
        for (i, prim) in d.paint_prims() {
            let owner = d.owners.get(i).copied().flatten();
            if !owner.is_some_and(|o| members.contains(&o)) {
                continue;
            }
            match prim {
                Prim::Fill { rings, .. } => rings.iter().flatten().for_each(&mut take),
                Prim::Line { pts, .. } => pts.iter().for_each(&mut take),
                _ => {}
            }
        }
        let colour = if i < hovered { canvas_pal().hover } else { canvas_pal().accent };
        let stroke = Stroke::new(1.0, colour);
        if lo.x.is_finite() && hi.x.is_finite() {
            let r = Rect::from_min_max(lo, hi).expand(6.0);
            let ring = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            p.extend(Shape::dashed_line(&ring, stroke, 6.0, 4.0));
        }
        let o = d.place.pos(d.view.px(inst.placement.at));
        p.line_segment([o - vec2(6.0, 0.0), o + vec2(6.0, 0.0)], Stroke::new(1.5, colour));
        p.line_segment([o - vec2(0.0, 6.0), o + vec2(0.0, 6.0)], Stroke::new(1.5, colour));
    }
}

/// The selected elements' outlines taken by `f` (on screen): where a move, a turn or a mirror
/// puts them.
fn ghost(p: &Painter, place: Place, d: &Drawing, selected: &[Id], f: &dyn Fn(Pos2) -> Pos2) {
    let stroke = Stroke::new(1.0, pal().accent);
    let at = |q: &(f32, f32)| f(place.pos(*q));
    let selected: HashSet<Id> = selected.iter().copied().collect();
    for (i, prim) in d.paint_prims() {
        let owner = d.owners.get(i).copied().flatten();
        if !owner.is_some_and(|id| selected.contains(&id)) {
            continue;
        }
        match prim {
            Prim::Fill { rings, .. } => {
                for r in rings {
                    p.add(Shape::closed_line(r.iter().map(at).collect(), stroke));
                }
            }
            Prim::Line { pts, closed: true, .. } => {
                p.add(Shape::closed_line(pts.iter().map(at).collect(), stroke));
            }
            Prim::Line { pts, .. } => {
                p.add(Shape::line(pts.iter().map(at).collect(), stroke));
            }
            Prim::Image { .. } | Prim::Text { .. } => {}
        }
    }
}

/// Most elements a paste's preview draws one by one; past them, its box.
const PASTE_GHOSTS: usize = 400;

/// What Paste from Clipboard would put down with its middle at `at`, in the plan of frame `to`: each element drawn as the
/// clipboard's project draws it, moved there; or, for a large clipboard, the box round it.
fn paste_ghost(p: &Painter, origin: Pos2, v: &View, ps: &crate::clipboard::Pasting, to: &bimcraft_core::clipboard::Frame, at: P2) {
    let c = &ps.clip;
    let Some([lo, hi]) = c.extent_in(to) else { return };
    let delta = at - (lo + hi) * 0.5;
    let screen = |d: P2| {
        let (x, y) = v.along(d);
        vec2(x as f32, y as f32)
    };
    if c.source.ids.len() > PASTE_GHOSTS {
        let (a, b) = (pos(origin, v.px(lo + delta)), pos(origin, v.px(hi + delta)));
        p.rect_stroke(Rect::from_two_pos(a, b), 0.0, Stroke::new(1.0, pal().accent), egui::StrokeKind::Middle);
        return;
    }
    // Only what was copied: what the clipboard holds besides (the levels, a door's wall) isn't pasted.
    let pasted: Vec<Id> = c.source.ids.iter().copied().filter(|id| c.shift_of(*id, to).is_some()).collect();
    for (d, shift) in ps.drawings(*v, to).iter() {
        let by = screen(delta + *shift);
        ghost(p, Place::at(origin), d, &pasted, &|pt| pt + by);
    }
}

/// A short reading drawn where a tool previews, on a soft background so it stays legible over
/// what's drawn: `text` anchored at `at` as `align` says.
pub(crate) fn tag(p: &Painter, at: Pos2, align: Align2, text: impl Into<String>) {
    let galley = p.layout_no_wrap(text.into(), FontId::proportional(12.0), pal().accent);
    let rect = inside(align.anchor_size(at, galley.size()), p.clip_rect());
    p.rect_filled(rect.expand2(vec2(3.0, 1.0)), 2.0, pal().surface.gamma_multiply(0.85));
    p.galley(rect.min, galley, pal().accent);
}

/// `rect` moved inside `clip`, never cut by the view's edge: a snap's name over a point at the top is read a line lower,
/// not as half a name.
pub(crate) fn inside(rect: Rect, clip: Rect) -> Rect {
    let clip = clip.shrink(2.0);
    let dx = (clip.left() - rect.left()).max(0.0) - (rect.right() - clip.right()).max(0.0);
    let dy = (clip.top() - rect.top()).max(0.0) - (rect.bottom() - clip.bottom()).max(0.0);
    rect.translate(vec2(dx, dy))
}

/// The reading's field in hand: `text` in the accent's selection fill with white lettering, as the pill's boxed field is,
/// so the same token looks the same wherever it is read.
fn selection_box(p: &Painter, at: Pos2, align: Align2, text: &str) {
    let galley = p.layout_no_wrap(text.to_owned(), FontId::proportional(12.0), Color32::WHITE);
    let rect = align.anchor_size(at, galley.size());
    p.rect_filled(rect.expand2(vec2(4.0, 1.5)), 3.0, canvas_pal().accent);
    p.galley(rect.min, galley, Color32::WHITE);
}

/// What the guides at a point say: the one inference, or the two that cross there, so a point both
/// of them lock says which two.
pub(crate) fn alignment_tag(alignments: &[bimcraft_core::alignment::AlignmentResult]) -> String {
    match alignments {
        [] => String::new(),
        [one] => t(one.axis.name()).to_string(),
        [a, b, ..] => tf("Intersection: {}, {}", &[t(a.axis.name()), t(b.axis.name())]),
    }
}

/// A badge: `text` in a compact pill beside the glyph at `at`, in the guide ink, kept inside the
/// painter's edge and off the guide lines through the glyph (`lines`, their screen angles).
pub(crate) fn badge(p: &Painter, at: Pos2, text: impl Into<String>, ink: GuideInk, lines: &[f32]) -> Rect {
    let galley = p.layout_no_wrap(text.into(), FontId::proportional(11.5), ink.badge_text);
    let size = galley.size() + vec2(12.0, 6.0);
    let rect = badge_rect(at, size, p.clip_rect(), lines);
    let radius = rect.height() / 2.0;
    p.rect_filled(rect, radius, ink.badge);
    p.rect_stroke(rect, radius, Stroke::new(1.0, ink.badge_edge), StrokeKind::Inside);
    p.galley(rect.min + vec2(6.0, 3.0), galley, ink.badge_text);
    rect
}

/// Where a badge of `size` goes beside the glyph at `at`, inside `clip`: of the four corners round the glyph, the one
/// whose middle lies farthest from the guide lines through it (`lines`, screen angles), so a ray never runs under it.
/// Right and below when nothing runs through the glyph, and never past the view's edge.
pub(crate) fn badge_rect(at: Pos2, size: Vec2, clip: Rect, lines: &[f32]) -> Rect {
    let (gap, edge) = (12.0, 6.0);
    let corners = [vec2(gap, gap), vec2(-gap - size.x, gap), vec2(gap, -gap - size.y), vec2(-gap - size.x, -gap - size.y)];
    // How far a corner's middle is from the nearest guide line: a line runs both ways, so the angle is taken modulo a
    // half turn, and its nearer side is the distance.
    let clearance = |offset: Vec2| {
        let c = offset + size * 0.5;
        let a = c.y.atan2(c.x);
        lines.iter().fold(f32::INFINITY, |nearest, &line| {
            let d = (a - line).rem_euclid(std::f32::consts::PI);
            nearest.min(d.min(std::f32::consts::PI - d))
        })
    };
    let mut offset = vec2(gap, gap);
    let mut best = f32::NEG_INFINITY;
    for c in corners {
        let d = clearance(c);
        // Only a corner appreciably clearer than the ones before it takes the badge: a crossing at a right angle leaves
        // every corner as far, and the default (right and below) is the one to keep.
        if d > best + 0.02 {
            (offset, best) = (c, d);
        }
    }
    let x = (at.x + offset.x).clamp(clip.left() + edge, (clip.right() - edge - size.x).max(clip.left() + edge));
    let y = (at.y + offset.y).clamp(clip.top() + edge, (clip.bottom() - edge - size.y).max(clip.top() + edge));
    Rect::from_min_size(pos2(x, y), size)
}

/// What holds the point being placed: nothing, one guide (the direction it runs on the screen), or two
/// guides crossing. The cursor's own glyph says which.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Lock {
    #[default]
    Free,
    One(Vec2),
    Cross,
}

/// The glyph a refined cursor takes when guides hold the point: a crosshair with nothing on it, a dot with a tick
/// square across one guide, or a bullseye where two cross.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LockGlyph {
    Crosshair,
    Slide(Vec2),
    Bullseye,
}

/// The pointer a guide is found from, and whether `Shift` is holding a step: the two things the snap's own rounded point
/// cannot say. One value so `alignments_for` stays within clippy's argument count.
#[derive(Clone, Copy)]
struct GuideAt {
    at: P2,
    square: bool,
}

/// What the guides hold `kind` with, if they hold it: `None` leaves the point its own marker (an angle step's dot, a
/// wall's square). The lock wins over an angle step, so a point both a step and two guides hold says which guides.
pub(crate) fn lock_glyph(kind: Kind, lock: Lock, refined: bool) -> Option<LockGlyph> {
    if !refined || !matches!(kind, Kind::Free | Kind::Angle) {
        return None;
    }
    match lock {
        Lock::Cross => Some(LockGlyph::Bullseye),
        Lock::One(d) => Some(LockGlyph::Slide(d)),
        Lock::Free if kind == Kind::Free => Some(LockGlyph::Crosshair),
        Lock::Free => None,
    }
}

/// The guide ink and its screen sizes, built once a frame: the hairline, the tail past the cursor, and which look.
/// The drawing helpers take this instead of a `refined` flag and re-deriving the ink.
#[derive(Clone, Copy)]
pub(crate) struct GuideLook {
    pub(crate) ink: GuideInk,
    pub(crate) hair: f32,
    pub(crate) tail: f32,
    pub(crate) refined: bool,
}

impl GuideLook {
    pub(crate) fn of(p: &Painter, refined: bool) -> Self {
        Self { ink: guide_ink(), hair: 1.0 / p.pixels_per_point(), tail: 100.0, refined }
    }

    #[cfg(test)]
    pub(crate) fn plain(hair: f32, tail: f32, refined: bool) -> Self {
        Self { ink: guide_ink(), hair, tail, refined }
    }
}

/// The shapes the guides at a point draw: each guide's ray to the view's edge, the stronger segment from
/// its source to the point it locks, and its source's mark. `to` and `along` put a model point and a
/// model direction on the screen; `look` picks the thin ink over the dashed magenta of old.
pub(crate) fn alignment_shapes(
    alignments: &[AlignmentResult],
    to: impl Fn(P2) -> Pos2,
    along: impl Fn(P2) -> Vec2,
    look: GuideLook,
) -> Vec<Shape> {
    let ink = look.ink;
    let mut out = Vec::new();
    // A hairline is one physical pixel; on an axis it is put on the pixel grid, where it is crisp, not two pale
    // halves straddling an edge.
    let ppp = 1.0 / look.hair.max(f32::EPSILON);
    let on_grid = |v: f32| ((v * ppp).floor() + 0.5) / ppp;
    for res in alignments {
        let mut at = to(res.snapped_point);
        let mut source = to(res.reference_point);
        let d = along(res.axis.direction());
        let d = if d.length() > f32::EPSILON { d / d.length() } else { vec2(1.0, 0.0) };
        // The ray and the relation share the line, so both are put on the same grid.
        if d.x.abs() < 1e-3 {
            (at.x, source.x) = (on_grid(at.x), on_grid(at.x));
        } else if d.y.abs() < 1e-3 {
            (at.y, source.y) = (on_grid(at.y), on_grid(at.y));
        }
        if look.refined {
            // The relation itself, from the marked edge's nearest end (or the reference point) to the point it locks — but
            // only the last screen-wide stretch of it in the strong ink. A 40 m grid's source is 200 px away at 1:100, and
            // its whole length would run across the plan as if the guide were the element.
            let reach = (at - source).length();
            let near = if reach > look.tail { at + (source - at) / reach * look.tail } else { source };
            if reach > look.tail {
                // The rest of the relation fades in toward the strong end, so a long one has no hard cut where the strong
                // ink begins: a marked corner 200 px away still reads as one line from its halo to the point.
                for k in 0..3 {
                    let f0 = k as f32 / 3.0;
                    let f1 = (k + 1) as f32 / 3.0;
                    let a = source + (near - source) * f0;
                    let b = source + (near - source) * f1;
                    out.push(Shape::line_segment([a, b], Stroke::new(look.hair, ink.core.gamma_multiply(0.22 + 0.2 * k as f32))));
                }
            }
            out.push(Shape::line_segment([near, at], Stroke::new(look.hair, ink.core)));
            // A short tail past the cursor, fading: the plan stays clear of rays that run to the view's edge.
            for (i, alpha) in [0.5f32, 0.28, 0.12].into_iter().enumerate() {
                let (a, b) = (at + d * (look.tail * i as f32 / 3.0), at + d * (look.tail * (i + 1) as f32 / 3.0));
                out.push(Shape::line_segment([a, b], Stroke::new(look.hair, ink.ray.gamma_multiply(alpha))));
            }
            if !matches!(res.axis, AlignmentAxis::Inferred { .. }) {
                out.push(Shape::circle_filled(source, 2.5, ink.anchor));
                out.push(Shape::circle_stroke(source, 4.5, Stroke::new(look.hair, ink.anchor.gamma_multiply(0.45))));
            }
        } else {
            // Classic keeps its dashed look, still only beside the cursor.
            out.extend(Shape::dashed_line(&[at - d * 24.0, at + d * look.tail], Stroke::new(1.0, CLASSIC_GUIDE), 6.0, 4.0));
            // The point it comes from, marked: a borrowed direction's is the point being drawn from,
            // which already has the tool's own marker.
            if !matches!(res.axis, AlignmentAxis::Inferred { .. }) {
                out.push(Shape::rect_stroke(
                    Rect::from_center_size(source, vec2(7.0, 7.0)),
                    0.0,
                    Stroke::new(1.5, CLASSIC_ANCHOR),
                    StrokeKind::Middle,
                ));
            }
        }
    }
    out
}

/// Revit's magenta for an alignment guide, and the blue of the square that marks its source: the classic look.
pub(crate) const CLASSIC_GUIDE: Color32 = Color32::from_rgb(255, 0, 255);
pub(crate) const CLASSIC_ANCHOR: Color32 = Color32::from_rgb(0, 160, 255);

impl BimApp {
    /// The view's name in the bottom left corner of the canvas `rect`, over the view control bar where that floats over the corner.
    fn corner_name(&self, ctx: &egui::Context, p: &Painter, rect: Rect, name: &str) {
        let galley = p.layout_no_wrap(name.to_string(), FontId::proportional(12.0), pal().text);
        let at = rect.left_bottom() + vec2(12.0, -(self.bar_cover(ctx) + 8.0));
        let box_ = Align2::LEFT_BOTTOM.anchor_size(at, galley.size());
        p.rect_filled(box_.expand2(vec2(5.0, 2.0)), 3.0, pal().surface.gamma_multiply(0.85));
        p.galley(box_.min, galley, pal().text);
    }
}

/// A dimension line between the screen points `a` and `b`, held `off` px out to the side `n` of them, with a tick at each
/// end as a temporary dimension has; where its number goes.
fn dimension_line(p: &Painter, a: Pos2, b: Pos2, n: Vec2, off: f32) -> Pos2 {
    let (along, stroke) = (b - a, Stroke::new(1.0, pal().accent));
    let u = along / along.length().max(f32::EPSILON);
    p.line_segment([a + n * off, b + n * off], stroke);
    for e in [a, b] {
        p.line_segment([e + n * (off - 10.0).max(2.0), e + n * (off + 4.0)], stroke);
        p.line_segment([e + n * off - (u + n) * 3.0, e + n * off + (u + n) * 3.0], stroke);
    }
    a + along / 2.0 + n * (off + 11.0)
}

/// A padlock at `at` in `ink`: locked, its body filled and its shackle shut; open, its body hollow and its shackle swung up and
/// out about the foot it keeps on the body, so it can't be read as locked.
fn padlock(p: &Painter, at: Pos2, locked: bool, ink: Color32) {
    let body = Rect::from_center_size(at + vec2(0.0, 3.0), vec2(10.0, 8.0));
    p.rect_filled(body, 1.5, if locked { ink } else { pal().surface });
    p.rect_stroke(body, 1.5, Stroke::new(1.5, ink), StrokeKind::Middle);
    let top = body.top();
    let mut shackle: Vec<Pos2> = (0..=8)
        .map(|k| {
            let t = std::f32::consts::PI * k as f32 / 8.0;
            pos2(body.center().x - 3.0 * t.cos(), top - 4.0 * t.sin())
        })
        .collect();
    if !locked {
        // An open shackle, swung up and out about the foot it keeps on the body: clearly not shut.
        let pivot = pos2(body.center().x - 3.0, top);
        let turn = -0.7_f32;
        for pt in &mut shackle {
            let d = *pt - pivot;
            *pt = pivot + vec2(d.x * turn.cos() - d.y * turn.sin(), d.x * turn.sin() + d.y * turn.cos());
        }
    }
    p.add(Shape::line(shackle, Stroke::new(1.5, ink)));
}

/// An opening's temporary dimensions, drawn on `p` beside its host wall: from the face of the wall meeting its wall
/// before it (or the wall's start) to the middle of the opening, and from there to the next face (or the wall's end)
/// (`Model::opening_span`), each as where its number goes, its text, and its length in mm. None on a curved wall, and for
/// a span too short to draw.
pub(crate) fn opening_dimensions(p: &Painter, m: &Model, v: &View, o: &bimcraft_core::model::Opening) -> Vec<(Pos2, String, f64)> {
    let (Some(w), Some((start, end))) = (m.wall(o.host).filter(|w| w.arc == 0.0), m.opening_span(o)) else { return Vec::new() };
    let axis = Axis::of(w);
    let (origin, c) = (p.clip_rect().min, axis.at(o.offset, 0.0));
    let (from, to) = (axis.at(start, 0.0), axis.at(end, 0.0));
    let screen = |q: P2| pos(origin, v.px(q));
    let (a, b) = (screen(w.start), screen(w.end));
    let chord = b - a;
    if chord.length() < 1.0 {
        return Vec::new();
    }
    // On the side away from the middle of the view, where the door swings or the window faces out.
    let n = vec2(chord.y, -chord.x).normalized();
    let mid = a + chord / 2.0;
    let n = if (mid + n - p.clip_rect().center()).length() < (mid - n - p.clip_rect().center()).length() { -n } else { n };
    let off = (m.thickness(w) / 2.0 * v.scale) as f32 + 18.0;
    [(from, c), (c, to)]
        .into_iter()
        .filter(|(s, e)| screen(*s).distance(screen(*e)) >= 24.0)
        .map(|(s, e)| (dimension_line(p, screen(s), screen(e), n, off), m.length(s.dist(e)), s.dist(e)))
        .collect()
}

/// A straight wall's temporary dimensions to the nearest parallel wall or grid on its left and its right
/// (`Model::wall_clearances`), drawn on `p` square to it a little along it from its middle: which side, where its number
/// goes, its text and the clearance. None for a curved wall, a side with no such line, or a span too short to draw.
pub(crate) fn wall_dimensions(p: &Painter, m: &Model, v: &View, id: Id) -> Vec<(usize, Pos2, String, Clearance)> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    let origin = p.clip_rect().min;
    let screen = |q: P2| pos(origin, v.px(q));
    let along = screen(w.end) - screen(w.start);
    if along.length() < 24.0 {
        return Vec::new();
    }
    let side = along / along.length();
    m.wall_clearances(id)
        .into_iter()
        .enumerate()
        .filter_map(|(n, c)| Some((n, c?)))
        .filter(|(_, c)| screen(c.from).distance(screen(c.from + c.toward * c.distance)) >= 24.0)
        .map(|(n, c)| {
            let (a, b) = (screen(c.from), screen(c.from + c.toward * c.distance));
            (n, dimension_line(p, a, b, side, 36.0), m.length(c.distance), c)
        })
        .collect()
}

/// A column's or component's temporary dimensions, drawn on `p` beside it: how far it stands from the nearest wall centre
/// line or grid east, north, west and south (`Model::clearances`), each as which of the four, where its number goes, its
/// text and the clearance. None for any other element, and for a way with no line or a span too short to draw.
pub(crate) fn standing_dimensions(p: &Painter, m: &Model, v: &View, e: &Element) -> Vec<(usize, Pos2, String, Clearance)> {
    let (level, at, reach) = match e {
        Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => (c.level, c.at, m.column_outline(e)),
        Element::Component(c) => (c.level, c.at, m.component_pieces(c).into_iter().flat_map(|piece| piece.outline).collect()),
        _ => return Vec::new(),
    };
    let origin = p.clip_rect().min;
    let screen = |q: P2| pos(origin, v.px(q));
    // Clear of the element, out to its farthest corner.
    let off = (reach.iter().map(|q| q.dist(at)).fold(0.0, f64::max) * v.scale) as f32 + 18.0;
    m.clearances(level, at)
        .into_iter()
        .enumerate()
        .filter_map(|(n, c)| Some((n, c?)))
        .filter(|(_, c)| screen(at).distance(screen(at + c.toward * c.distance)) >= 24.0)
        .map(|(n, c)| {
            // East and west dimensions lie north of it, north and south ones east of it.
            let side = if n % 2 == 0 { vec2(0.0, -1.0) } else { vec2(1.0, 0.0) };
            (n, dimension_line(p, screen(at), screen(at + c.toward * c.distance), side, off), m.length(c.distance), c)
        })
        .collect()
}

/// A ruler from `a` to `b`: its line, and its graduations at round lengths at least 10 px apart,
/// every fifth longer. `look` draws the live drawing's fine one, quieter than the line it measures.
fn ruler_shapes(sc: &Scene, a: P2, b: P2, look: GuideLook) -> Vec<Shape> {
    let (pa, pb) = (sc.screen(a), sc.screen(b));
    let (spine, tick, long, short) = if look.refined {
        (Stroke::new(look.hair, look.ink.ruler), Stroke::new(look.hair, look.ink.tick), 6.0, 3.0)
    } else {
        (Stroke::new(2.0, canvas_pal().accent), Stroke::new(1.0, canvas_pal().accent), 7.0, 3.5)
    };
    let mut shapes = vec![Shape::line_segment([pa, pb], spine)];
    let len = pa.distance(pb);
    if len < 30.0 {
        return shapes;
    }
    let (u, step) = ((pb - pa) / len, (snap::graduation(sc.v.scale) * sc.v.scale) as f32);
    let n = vec2(u.y, -u.x);
    for k in 1..=((len / step) as usize).min(500) {
        let (at, half) = (pa + u * (step * k as f32), if k % 5 == 0 { long } else { short });
        shapes.push(Shape::line_segment([at - n * half, at + n * half], tick));
    }
    shapes
}

/// The angle at `c` on the screen between the screen rays `a` and `b`, as a small arc: dotted and muted in the refined
/// look, so it does not fight the walls. Screen vectors, because the arc is a screen size: a fixed model radius is a speck
/// at 1:100 and a page across at 1:10.
fn corner_arc(c: Pos2, a: Vec2, b: Vec2, look: GuideLook) -> Vec<Shape> {
    if a.length() < 30.0 || b.length() < 30.0 {
        return Vec::new();
    }
    let (a0, a1) = (a.y.atan2(a.x), b.y.atan2(b.x));
    // The way round that's the smaller angle.
    let mut sweep = a1 - a0;
    while sweep > std::f32::consts::PI {
        sweep -= std::f32::consts::TAU;
    }
    while sweep < -std::f32::consts::PI {
        sweep += std::f32::consts::TAU;
    }
    let radius = if look.refined { 26.0 } else { 22.0 };
    let pts: Vec<Pos2> = (0..=24).map(|i| a0 + sweep * i as f32 / 24.0).map(|t| c + vec2(t.cos(), t.sin()) * radius).collect();
    if look.refined {
        Shape::dashed_line(&pts, Stroke::new(look.hair, look.ink.arc), 2.5, 2.5)
    } else {
        vec![Shape::line(pts, Stroke::new(1.0, canvas_pal().accent))]
    }
}

/// What a preview draws on: the canvas, the model and its drawing, the level and the view.
struct Scene<'a> {
    p: &'a Painter,
    m: &'a Model,
    d: &'a Drawing,
    /// Where the drawing's own pixels go.
    place: Place,
    /// The level whose model the plan shows, and the plan's own key (the level's, or a plan view's): what annotation is in.
    level: Id,
    key: Id,
    v: &'a View,
}

impl Scene<'_> {
    fn screen(&self, pt: P2) -> Pos2 {
        pos(self.p.clip_rect().min, self.v.px(pt))
    }
}

/// Of the lines Align, Mirror and dimensions use on an element (a grid's, a wall's centre line,
/// faces and ends, a door's or a window's centre and jambs), the one nearest `p`.
pub(crate) fn nearest_line(m: &Model, id: Id, p: P2) -> Option<(P2, P2)> {
    m.reference_at(id, p, |_| true).and_then(|(r, _)| m.reference_line(&r).ok())
}

/// The same candidate for hover and a click: a model edge/axis, or, on the second pick,
/// a model pattern line when it is closer than the element's boundary.
fn alignment_line(m: &Model, key: Id, id: Id, at: P2, reach: f64, pattern: bool) -> Option<(Line, bool)> {
    let edge = bimcraft_core::align::nearest(m, id, at).filter(|(_, d)| *d <= reach);
    let fill = pattern.then(|| render::pattern_line_at(m, key, id, at, reach)).flatten();
    match (edge, fill) {
        (Some((_, distance)), Some(fill)) if geom::dist_to_segment(at, fill.0, fill.1) + 1e-6 < distance => Some((fill, true)),
        (Some((edge, _)), _) => Some((edge, false)),
        (None, Some(fill)) => Some((fill, true)),
        _ => None,
    }
}

/// While sketching, references can come from either scene; only the active sketch is editable.
/// Give a coincident draft line priority over the element whose boundary is being edited.
fn alignment_pick(
    m: &Model,
    key: Id,
    sketch: Option<&crate::sketch::Sketch>,
    reference: Option<Line>,
    hovered: Option<Id>,
    at: P2,
    reach: f64,
) -> Option<(draw::Picked, Line, bool)> {
    let draft = sketch.and_then(|sk| sk.alignment_at(at, reach));
    let model = hovered
        .filter(|_| sketch.is_none() || reference.is_none())
        .and_then(|id| alignment_line(m, key, id, at, reach, reference.is_some()).map(|(line, pattern)| (id, line, pattern)));
    match (draft, model) {
        (Some((_, _, d)), Some((id, other, pattern))) if geom::dist_to_segment(at, other.0, other.1) + 1e-6 < d => {
            Some((draw::Picked::Element(id), other, pattern))
        }
        (Some((i, line, _)), _) => Some((draw::Picked::Sketch(i), line, false)),
        (None, Some((id, line, pattern))) => Some((draw::Picked::Element(id), line, pattern)),
        _ => None,
    }
}

/// Degrees from the ray `centre`→`from` to the ray `centre`→`to`, counter-clockwise, in
/// (-180, 180]; each ray onto the nearest multiple of `inc` degrees when it's within a few
/// degrees of one.
pub(crate) fn angle_between(centre: P2, from: P2, to: P2, inc: f64) -> f64 {
    let (a, b) = (snap_angle(from - centre, inc), snap_angle(to - centre, inc));
    let d = (b.1.atan2(b.0) - a.1.atan2(a.0)).to_degrees();
    if d > 180.0 {
        d - 360.0
    } else if d <= -180.0 {
        d + 360.0
    } else {
        d
    }
}

/// A turn of `degrees` counter-clockwise in the model, about `c`, as the screen sees it (its y
/// runs down, so the turn runs the other way).
fn turned(c: Pos2, degrees: f64) -> impl Fn(Pos2) -> Pos2 {
    let (s, k) = (-degrees.to_radians()).sin_cos();
    let (s, k) = (s as f32, k as f32);
    move |q| {
        let d = q - c;
        c + vec2(d.x * k - d.y * s, d.x * s + d.y * k)
    }
}

/// The mirror across the screen line through `a` and `b`.
fn mirrored(a: Pos2, b: Pos2) -> impl Fn(Pos2) -> Pos2 {
    let u = (b - a).normalized();
    move |q| {
        let d = q - a;
        a + u * (2.0 * d.dot(u)) - d
    }
}

/// `p` to the nearest 10 mm.
fn round(p: P2) -> P2 {
    P2((p.0 / 10.0).round() * 10.0, (p.1 / 10.0).round() * 10.0)
}

fn point(p: P2) -> Value {
    json!([p.0, p.1])
}

/// `d`'s direction, turned onto the nearest multiple of `inc` degrees when it's within 3° of one
/// (less where they lie closer), as Revit's angle snaps do; `inc` outside 1 to 180 for none.
fn snap_angle(d: P2, inc: f64) -> P2 {
    let a = d.1.atan2(d.0);
    if !(1.0..=180.0).contains(&inc) {
        return P2(a.cos(), a.sin());
    }
    let step = inc.to_radians();
    let near = (a / step).round() * step;
    let a = if (a - near).abs() <= 3f64.to_radians().min(0.4 * step) { near } else { a };
    P2(a.cos(), a.sin())
}

/// `a` degrees turned into [0, 360).
fn norm_turn(a: f64) -> f64 {
    let a = a.rem_euclid(360.0);
    if a >= 360.0 { 0.0 } else { a }
}

/// An angle as a ruler reads it: to the hundredth of a degree.
fn degrees(a: f64) -> String {
    format!("{}°", (a * 100.0).round() / 100.0 + 0.0)
}

/// An angle as typed, in degrees: `30`, `30°`, `-45`. None when it does not read as one.
pub(crate) fn parse_angle(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches('°').trim();
    text.parse::<f64>().ok().filter(|a| a.is_finite())
}

/// A direction in degrees from east, the reference the reading's numbers and its arc use.
fn bearing(deg: f64) -> P2 {
    let r = deg.rem_euclid(360.0).to_radians();
    P2(r.cos(), r.sin())
}

/// A typed angle's four symmetric directions — 60 is also -60, 120 and -120 — and the one nearest the pointer: the
/// angle mirrors across the reference axis (east) and its perpendicular. A tie keeps the typed one, offered first, so a
/// pointer with no clear quadrant never turns the line; an explicit minus is the typed direction until it is swept.
fn mirrored_angle(angle: f64, toward: P2) -> P2 {
    let mut best = bearing(angle);
    let mut best_dot = best.dot(toward);
    for a in [-angle, 180.0 - angle, angle - 180.0] {
        let u = bearing(a);
        let dot = u.dot(toward);
        // A near tie is a tie: the number stays the direction until the pointer is clearly in another quadrant.
        if dot > best_dot + 1e-6 {
            (best, best_dot) = (u, dot);
        }
    }
    best
}

/// The point a tool picked first, while it has one.
fn start_of(tool: &Tool) -> &[P2] {
    match tool {
        Tool::Grid(start)
        | Tool::ReferencePlane(start)
        | Tool::RoomSeparator(start)
        | Tool::Move(start)
        | Tool::Copy(start)
        | Tool::Section(start)
        | Tool::DetailView(start)
        | Tool::Measure(start)
        | Tool::Run(_, start) => start.as_slice(),
        Tool::Member(pl) => pl.start.as_slice(),
        _ => &[],
    }
}

/// Every point a drawing tool has picked, for the snaps its next one takes from them: a chain's own points, or the one
/// point a tool began at. `Q` reads the same list the click's own snap does, whatever tool is drawing.
/// How near a framing system's grip a press must be, px.
const FRAMING_GRIP: f32 = 8.0;

/// A framing system box's grips in plan: its four corners, then its left, right, bottom and top side midpoints.
fn framing_grip_points(lo: [f64; 3], hi: [f64; 3]) -> [P2; 8] {
    let (x0, y0, x1, y1) = (lo[0], lo[1], hi[0], hi[1]);
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    [P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1), P2(x0, my), P2(x1, my), P2(mx, y0), P2(mx, y1)]
}

/// The box a drag from grip `k` to `p` leaves: a corner moves both its sides, a side midpoint one; its z stays.
fn framing_dragged_box(lo: [f64; 3], hi: [f64; 3], k: usize, p: P2) -> ([f64; 3], [f64; 3]) {
    let (mut x0, mut y0, mut x1, mut y1) = (lo[0], lo[1], hi[0], hi[1]);
    let (x, y) = (p.0, p.1);
    match k {
        0 => {
            x0 = x.min(x1 - 100.0);
            y0 = y.min(y1 - 100.0);
        }
        1 => {
            x1 = x.max(x0 + 100.0);
            y0 = y.min(y1 - 100.0);
        }
        2 => {
            x1 = x.max(x0 + 100.0);
            y1 = y.max(y0 + 100.0);
        }
        3 => {
            x0 = x.min(x1 - 100.0);
            y1 = y.max(y0 + 100.0);
        }
        4 => x0 = x.min(x1 - 100.0),
        5 => x1 = x.max(x0 + 100.0),
        6 => y0 = y.min(y1 - 100.0),
        _ => y1 = y.max(y0 + 100.0),
    }
    ([x0, y0, lo[2]], [x1, y1, hi[2]])
}

fn picked(tool: &Tool) -> Vec<P2> {
    match tool {
        Tool::Wall(p) | Tool::Railing(p) | Tool::Mass(p) | Tool::DetailLine(p) | Tool::SketchLine(p) | Tool::Stair(p) | Tool::Ramp(p) => {
            p.clone()
        }
        Tool::ExtrusionRoof(p) => p.clone(),
        Tool::Grid(p)
        | Tool::ReferencePlane(p)
        | Tool::RoomSeparator(p)
        | Tool::Move(p)
        | Tool::Copy(p)
        | Tool::Section(p)
        | Tool::SlopeArrow(p)
        | Tool::AddSplitLine(p)
        | Tool::Measure(p)
        | Tool::Run(_, p) => p.iter().copied().collect(),
        Tool::Member(pl) => pl.start.iter().copied().collect(),
        Tool::Mirror { start, .. }
        | Tool::PatternCorner(start)
        | Tool::Shaft(start)
        | Tool::DetailView(start)
        | Tool::RepeatingDetail(start) => start.iter().copied().collect(),
        _ => Vec::new(),
    }
}

/// A selection box from pixel `from` to `q` of a view in `rect`: Revit draws a crossing box (right
/// to left) dashed, a window box solid.
pub(crate) fn box_shapes(rect: Rect, from: (f32, f32), q: (f32, f32)) -> Vec<Shape> {
    let r = Rect::from_two_pos(pos(rect.min, from), pos(rect.min, q));
    let fill = Shape::rect_filled(r, 0.0, pal().accent.gamma_multiply(0.08));
    if q.0 < from.0 {
        let ring = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        let mut out = vec![fill];
        out.extend(Shape::dashed_line(&ring, Stroke::new(1.0, pal().accent), 6.0, 4.0));
        out
    } else {
        vec![fill, Shape::rect_stroke(r, 0.0, Stroke::new(1.0, pal().accent), StrokeKind::Middle)]
    }
}

/// What the Dimension tool takes of element `id` at `p`, after `refs`: an end of one of its lines within `near` mm (a wall's
/// end or corner, a line's or a grid's end, a jamb's), as Archicad and Revit snap to them, else one of its lines parallel
/// to the first line picked.
fn dimension_pick(m: &Model, refs: &[Reference], id: Id, p: P2, near: f64) -> Option<Reference> {
    if let Some((r, _)) = m.endpoint_at(id, p).filter(|(_, d)| *d <= near) {
        return Some(r);
    }
    reference_for(m, DimKind::Aligned, refs.iter().find(|r| r.point.is_none()), id, p, near)
}

/// The references of element `id` a dimension after `refs` may take at `p`, nearest first, apart from those it has already:
/// its corners and ends, and its lines parallel to the first line picked. What Tab steps through as the pointer is over an
/// element, so the one a click would take is seen before it is.
fn dimension_references(m: &Model, refs: &[Reference], id: Id, p: P2, near: f64) -> Vec<Reference> {
    let first = refs.iter().find(|r| r.point.is_none()).and_then(|r| m.reference_line(r).ok());
    let mut out: Vec<(f64, Reference)> = Vec::new();
    for (r, q) in m.reference_points(id) {
        if refs.contains(&r) {
            continue;
        }
        let d = q.dist(p);
        if d <= near {
            out.push((d, r));
        }
    }
    for (r, l) in m.reference_lines(id) {
        if refs.contains(&r) {
            continue;
        }
        if let Some((a, b)) = first
            && !geom::parallel(a, b, l.0, l.1)
        {
            continue;
        }
        let d = geom::dist_to_segment(p, l.0, l.1);
        if d <= near {
            out.push((d, r));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|(_, r)| r).collect()
}

/// Of element `id`'s lines that a dimension of `kind` can take after `first` (for an aligned one,
/// parallel to it; for an angular one, across it), the nearest `p`, if it's within `near` mm: a
/// wall's far end isn't picked by a click on its middle.
fn reference_for(m: &Model, kind: DimKind, first: Option<&Reference>, id: Id, p: P2, near: f64) -> Option<Reference> {
    let first = first.and_then(|r| m.reference_line(r).ok());
    let keep = |l: Line| first.is_none_or(|(a, b)| geom::parallel(a, b, l.0, l.1) == (kind == DimKind::Aligned));
    m.reference_at(id, p, keep).filter(|(_, d)| *d <= near).map(|(r, _)| r)
}

/// The modifier keys held at the last primary-button release (else now): Ctrl adds to the
/// selection, Shift takes away.
pub(crate) fn click_modifiers(ui: &Ui) -> Modifiers {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::PointerButton { button: PointerButton::Primary, pressed: false, modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(i.modifiers)
    })
}

mod guides;
mod input;
mod tools;

/// The line reading's two numbers and the state of the field that takes the digits: which one is boxed (`None` in
/// Idle), whether a caret sits in it, and which of the two is locked to a typed value rather than following the
/// pointer. One value for the pill, the classic label and the tests, so they cannot read differently.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reading {
    pub len: String,
    pub ang: String,
    pub focus: Option<usize>,
    pub caret: bool,
    pub len_locked: bool,
    pub ang_locked: bool,
}

impl Reading {
    /// The reading as text, the boxed field in brackets and a caret where one is typed: the classic look's label.
    pub(crate) fn text(&self) -> String {
        let (len, ang) = match self.focus {
            Some(0) => (format!("[{}]{}", self.len, if self.caret { "|" } else { "" }), self.ang.clone()),
            Some(_) => (self.len.clone(), format!("[{}]{}", self.ang, if self.caret { "|" } else { "" })),
            None => (self.len.clone(), self.ang.clone()),
        };
        format!("{len}  {ang}")
    }
}

/// A live reading in a pill of its own: the length and angle on the guide ink's paper, on the outside of the segment it
/// measures and kept inside the painter's edge, so neither the line, the corner's arc nor the badge behind it cuts the number.
fn reading_pill(p: &Painter, from: Pos2, to: Pos2, prev: Option<Pos2>, reading: &Reading, ink: GuideInk, avoid: Option<Rect>) -> Rect {
    let font = FontId::proportional(11.5);
    // Laid out without a colour, so each token takes the tone it is drawn in: the field in hand is white on the accent.
    let len = p.layout_no_wrap(reading.len.clone(), font.clone(), Color32::PLACEHOLDER);
    let ang = p.layout_no_wrap(reading.ang.clone(), font.clone(), Color32::PLACEHOLDER);
    // The selection fill keeps 4 px round its text and room for the caret; the pill keeps 4 px round the fill, so neither
    // crowds the other's edge.
    let box_pad = vec2(4.0, 2.0);
    let pad = vec2(4.0, 3.0);
    let gap = 8.0;
    let caret = if reading.caret { 3.0 } else { 0.0 };
    let height = len.size().y.max(ang.size().y);
    let boxed = |w: f32| w + box_pad.x * 2.0 + caret;
    let inner = match reading.focus {
        Some(0) => boxed(len.size().x) + gap + ang.size().x,
        Some(_) => len.size().x + gap + boxed(ang.size().x),
        None => len.size().x + gap + ang.size().x,
    };
    let size = vec2(inner + pad.x * 2.0, height + box_pad.y * 2.0 + pad.y * 2.0);
    let at = reading_spot(from, to, prev, size, avoid);
    let clip = p.clip_rect();
    let c = pos2(
        at.x.clamp(clip.left() + 4.0 + size.x / 2.0, (clip.right() - 4.0 - size.x / 2.0).max(clip.left() + 4.0 + size.x / 2.0)),
        at.y.clamp(clip.top() + 4.0 + size.y / 2.0, (clip.bottom() - 4.0 - size.y / 2.0).max(clip.top() + 4.0 + size.y / 2.0)),
    );
    let rect = Rect::from_center_size(c, size);
    let radius = rect.height() / 2.0;
    p.rect_filled(rect, radius, ink.badge);
    p.rect_stroke(rect, radius, Stroke::new(1.0, ink.badge_edge), StrokeKind::Inside);
    let y = rect.center().y - height / 2.0;
    let mut x = rect.min.x + pad.x;
    // The field Tab is on: the accent's selection fill, white lettering and a caret when a number is being typed. The
    // other keeps the pill's own ink, quieter while it is locked to a typed value and no longer follows the pointer.
    for (i, galley) in [(0usize, len), (1usize, ang)] {
        if reading.focus == Some(i) {
            let box_rect = Rect::from_min_size(pos2(x, y - box_pad.y), vec2(boxed(galley.size().x), height + box_pad.y * 2.0));
            p.rect_filled(box_rect, 4.0, canvas_pal().accent);
            let text_at = pos2(x + box_pad.x, y);
            p.galley(text_at, galley.clone(), Color32::WHITE);
            if reading.caret {
                let cx = text_at.x + galley.size().x + 1.5;
                p.line_segment([pos2(cx, y + 1.0), pos2(cx, y + height - 1.0)], Stroke::new(1.2, Color32::WHITE));
            }
            x = box_rect.max.x + gap;
        } else {
            let locked = if i == 0 { reading.len_locked } else { reading.ang_locked };
            let tone = if locked { ink.badge_text.gamma_multiply(0.55) } else { ink.badge_text };
            p.galley(pos2(x, y), galley.clone(), tone);
            x += galley.size().x + gap;
        }
    }
    rect
}

/// Where a reading pill of `size` goes for the segment `from` → `to`, turning at `prev`: past the segment's middle on the
/// outside of the turn, far enough along the normal that the pill's own box projected on the normal clears the line (a
/// fixed offset lets a wide pill cross back over a steep segment), and farther out again where the badge at `avoid` or the
/// corner's arc would reach it.
pub(crate) fn reading_spot(from: Pos2, to: Pos2, prev: Option<Pos2>, size: Vec2, avoid: Option<Rect>) -> Pos2 {
    let d = to - from;
    let len = d.length();
    let dir = if len > f32::EPSILON { d / len } else { vec2(1.0, 0.0) };
    let mut n = vec2(dir.y, -dir.x);
    if let Some(prev) = prev
        && n.dot(prev - from) < 0.0
    {
        n = -n;
    }
    let half = 0.5 * (n.x.abs() * size.x + n.y.abs() * size.y);
    let middle = from + dir * (len * 0.5);
    let mut off = (6.0 + half).max((45.0f32.powi(2) - (len * 0.5).powi(2)).max(0.0).sqrt());
    if let Some(avoid) = avoid {
        // The badge sits by the cursor, at the segment's other end: step along the normal until the two boxes part.
        let beyond = (avoid.center() - middle).dot(n) + 0.5 * (n.x.abs() * avoid.width() + n.y.abs() * avoid.height()) + half + 6.0;
        off = off.max(beyond);
    }
    middle + n * off
}

impl BimApp {
    /// `Q`: marks the point or edge under the pointer as a snap reference for this command, or unmarks it. It works
    /// before the first point, so a wall can start where two marked references cross.
    pub(crate) fn pin_under_cursor(&mut self) {
        let Some(key) = self.plan_key() else { return };
        let Some(v) = self.canvas.view(key) else { return };
        let Some(cursor) = self.canvas.cursor else { return };
        let m = Arc::clone(&self.session.model);
        let level = m.plan_level(key).unwrap_or(key);
        let chain = picked(&self.tool);
        let at = v.px(cursor);
        let f = self.snap(&m, level, &v, at, &chain, false);
        let Some(target) = self.pin_target(&m, level, key, &v, at, &f) else { return };
        let lines = target.lines(&m, level, m.guid(key));
        let marked = self.canvas.pins.borrow_mut().toggle(key, target, lines);
        // The hover that pressed Q has had its mark: the ring must not fill and take it back while the hand rests, nor
        // while it crosses the other faces of the same wall.
        let here = pos2(self.canvas.rect.min.x + at.0, self.canvas.rect.min.y + at.1);
        self.canvas.dwell.set(None);
        self.canvas.dwell_quiet.set(Some((target.id(), here)));
        let text = match marked {
            crate::guide_refs::Marked::New => t("Snap reference marked"),
            crate::guide_refs::Marked::Cleared => t("Snap reference cleared"),
            crate::guide_refs::Marked::Moved => t("Snap reference moved"),
        };
        self.status = Status { text: text.to_string(), error: false };
    }

    /// Under Modify Sub Elements, a drag from one of the selected floor's shape points moves it in plan, snapped, at its
    /// height, the split lines ending there going with it; on release, one `edit_shape`. Whether it took the release, which is
    /// then no click.
    pub(crate) fn shape_grip_drag(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        view: &bimcraft_core::render::View,
        level: Id,
    ) -> bool {
        let floor = self.selected_shapeable().filter(|_| self.tool == Tool::ModifySubElements);
        let Some(f) = floor.and_then(|id| self.session.model.shapeable(id).ok()) else {
            if self.shape_grip.take().is_some() {
                self.shape_preview = None;
            }
            return false;
        };
        if response.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            self.shape_grip =
                f.shape.point_near(view.mm((o.x - rect.min.x, o.y - rect.min.y)), f64::from(crate::section_box::GRIP) / view.scale);
        }
        let Some(from) = self.shape_grip else { return false };
        if !response.drag_stopped() {
            // While it's dragged, the floor as it would be with the point where the cursor snaps.
            if let Some(q) = ui.input(|i| i.pointer.latest_pos()) {
                let m = std::sync::Arc::clone(&self.session.model);
                let to = self.snap(&m, level, view, (q.x - rect.min.x, q.y - rect.min.y), &[], false).at;
                self.shape_preview = Some(Floor { shape: f.shape.moved(from, to), ..f });
            }
            return false;
        }
        (self.shape_grip, self.shape_preview) = (None, None);
        let Some(q) = ui.input(|i| i.pointer.latest_pos()) else { return true };
        let m = std::sync::Arc::clone(&self.session.model);
        let to = self.snap(&m, level, view, (q.x - rect.min.x, q.y - rect.min.y), &[], false).at;
        self.snap_once = None;
        if to.dist(from) <= TOL {
            return true;
        }
        if let Some(id) = floor {
            self.edit_shape(id, &f.shape.moved(from, to));
        }
        true
    }

    /// While a floor is shaped, each of its points' heights beside it, as the Options Bar's Elevation reads them (relative,
    /// or with Absolute above the level); under Modify Sub Elements, a grip on each, the one held at the cursor.
    pub(crate) fn shape_overlay(&mut self, ui: &mut Ui, m: &Model, view: &bimcraft_core::render::View, rect: Rect, level: Id) {
        self.shape_label_rects.clear();
        let Some(f) = self.shaping().and_then(|id| m.shapeable(id).ok()) else {
            self.shape_label_edit = None;
            self.shape_picked.clear();
            return;
        };
        let f = &f;
        let p = ui.painter_at(rect);
        let at = |q: P2| {
            let (x, y) = view.px(q);
            rect.min + vec2(x, y)
        };
        let cursor = self
            .shape_grip
            .and_then(|_| ui.input(|i| i.pointer.latest_pos()))
            .map(|q| self.snap(m, level, view, (q.x - rect.min.x, q.y - rect.min.y), &[], false).at);
        // Its points, edges, split lines and creases as edit mode colours them; the grip under the cursor lit, the selection
        // thick.
        let marks = crate::shape::marks(m, f);
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|h| rect.contains(*h));
        // Under Modify Sub Elements, what a click there would pick, a point or an edge; under the others, the point.
        let lit = hover.filter(|_| self.shape_grip.is_none()).and_then(|h| {
            if self.tool == Tool::ModifySubElements {
                let q = view.mm((h.x - rect.min.x, h.y - rect.min.y));
                crate::shape::Sub::of(&bimcraft_core::view3d::shape_pick_plan(m, f, q, 2.0 * f64::from(PICK) / view.scale))
            } else {
                let near = marks.points.iter().map(|(q, ..)| (*q, at(*q).distance(h))).filter(|(_, d)| *d <= 8.0);
                near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(q, _)| crate::shape::Sub::Point(q))
            }
        });
        // Modify Sub Elements' selection, shown only while it's on.
        let picked = if self.tool == Tool::ModifySubElements { self.shape_picked.clone() } else { Vec::new() };
        crate::shape::draw_marks(&p, &marks, |a| at(P2(a[0], a[1])), &picked, lit);
        // The creases the drag would leave, dashed over the ones there are.
        for [a, b] in self.shape_preview.as_ref().map(|f| m.shape_creases(f)).unwrap_or_default() {
            p.extend(egui::Shape::dashed_line(&[at(P2(a[0], a[1])), at(P2(b[0], b[1]))], Stroke::new(1.5, pal().accent), 6.0, 4.0));
        }
        // Each point's height beside it, and the selection's (an edge's at its middle): a click on one types it. A point held
        // follows the cursor.
        let mut labels: Vec<(P2, Vec<P2>)> = f.shape.points.iter().map(|x| (x.at, vec![x.at])).collect();
        for s in picked {
            if !labels.iter().any(|(q, _)| q.dist(s.at()) <= TOL) {
                labels.push((s.at(), s.ends()));
            }
        }
        for (q, ends) in labels {
            let text = self.heights_text(f, &ends);
            let held = self.shape_grip.is_some_and(|g| g.dist(q) <= TOL);
            if held {
                let c = at(cursor.unwrap_or(q));
                p.circle_filled(c, 5.5, pal().accent);
                tag(&p, c + vec2(8.0, -8.0), Align2::LEFT_BOTTOM, text);
            } else {
                let r = self.shape_label(ui, at(q) + vec2(8.0, -8.0), q, &ends, &text);
                self.shape_label_rects.push(r);
            }
        }
    }
}

/// The shapes a view's marked references draw: a dot and a ring on a marked point, the line itself for a marked edge. A pin
/// is never a square and never a filled block: the classic guide's blue square is the only square a guide shows.
pub(crate) fn pin_shapes(pins: &[crate::guide_refs::Pin], to: impl Fn(P2) -> Pos2, hair: f32) -> Vec<Shape> {
    let ink = guide_ink();
    let mut out = Vec::new();
    for pin in pins {
        match pin.target {
            crate::guide_refs::PinTarget::Point { at, .. } => {
                let c = to(at);
                out.push(Shape::circle_stroke(c, 6.5, Stroke::new(hair, ink.anchor.gamma_multiply(0.5))));
                out.push(Shape::circle_filled(c, 2.5, ink.core));
            }
            crate::guide_refs::PinTarget::Edge { a, b, .. } => {
                out.push(Shape::line_segment([to(a), to(b)], Stroke::new(1.5, ink.core.gamma_multiply(0.85))));
            }
        }
    }
    out
}

/// What a snap is called, for its tag and the status box: a wall's own line says which of its three it is — its exterior
/// face, its centre line or its interior face — and every other snap says what kind it is, with the element it came from:
/// "Exterior Face of Wall 100231", "Endpoint of Detail Line 100012", "Nearest".
pub(crate) fn snap_name(m: &Model, f: &Found) -> String {
    let Some((id, e)) = f.source.and_then(|id| Some((id, m.elements.get(id)?))) else {
        return t(f.kind.name()).to_string();
    };
    let of = crate::lang::category(e.category(), false);
    // A wall says which of its three lines it snapped to, as its dimensions do; anything else says what kind of snap it is.
    // TRANSLATORS: what a point snapped to, then the category and id of its element: "Exterior Face of Wall 100231".
    let what = match (f.face, e.category()) {
        (Some(Face::Left), "wall") => t("Exterior Face"),
        (Some(Face::Right), "wall") => t("Interior Face"),
        (Some(_), "wall") => t("Centreline"),
        _ => t(f.kind.name()),
    };
    tf("{} of {} {}", &[what, &of, &id.to_string()])
}

/// A snap's marker at `at` on screen, by what it snapped to (`kind`), its guide dashed from `from` (the point it runs from,
/// on screen) on past it, and `name` beside it: the plan's and a family's sketch's alike. `lock` says what holds a free
/// point, which changes its marker; `look` is the frame's ink, refined or classic as Manage > Snaps chose.
pub(crate) fn snap_mark(p: &Painter, at: Pos2, from: Option<Pos2>, kind: Kind, lock: Lock, look: GuideLook, name: String) {
    let (ink, hair) = (look.ink, look.hair);
    let stroke = Stroke::new(if look.refined { 1.5 } else { 2.0 }, canvas_pal().accent);
    if let Some(a) = from
        && a.distance(at) > 1.0
    {
        // Back to the point it runs from, but no further than a screen's width: past that it can't be seen, and a point far
        // off would make a dash for every 10 px.
        let u = (at - a).normalized();
        let back = a.distance(at).min(4000.0) + 24.0;
        let (stroke, dash, gap) = if look.refined {
            (Stroke::new(hair, canvas_pal().accent.gamma_multiply(0.6)), 4.0, 4.0)
        } else {
            (Stroke::new(1.0, canvas_pal().accent), 6.0, 4.0)
        };
        p.extend(Shape::dashed_line(&[at - u * back, at + u * 28.0], stroke, dash, gap));
    }
    // The guides' glyph comes first: a point both an angle step and two guides hold says which guides, not the step.
    if let Some(glyph) = lock_glyph(kind, lock, look.refined) {
        match glyph {
            LockGlyph::Bullseye => {
                p.circle_stroke(at, 7.0, Stroke::new(hair, ink.core));
                p.circle_stroke(at, 3.9, Stroke::new(hair, ink.anchor.gamma_multiply(0.5)));
                p.circle_filled(at, 1.5, ink.core);
            }
            LockGlyph::Slide(d) => {
                p.circle_filled(at, 2.5, ink.core);
                // Square on the guide: the way the point can still slide.
                let n = vec2(-d.y, d.x) * 3.5;
                p.line_segment([at - n, at + n], Stroke::new(hair, ink.core));
            }
            LockGlyph::Crosshair => {
                p.line_segment([at - vec2(5.0, 0.0), at + vec2(5.0, 0.0)], Stroke::new(hair, ink.cursor));
                p.line_segment([at - vec2(0.0, 5.0), at + vec2(0.0, 5.0)], Stroke::new(hair, ink.cursor));
                p.circle_filled(at, 1.2, ink.cursor);
            }
        }
        return;
    }
    match kind {
        Kind::Endpoint => {
            p.rect_stroke(Rect::from_center_size(at, vec2(11.0, 11.0)), 0.0, stroke, StrokeKind::Middle);
        }
        Kind::Midpoint => {
            p.add(Shape::closed_line(vec![at + vec2(0.0, -6.0), at + vec2(6.0, 5.0), at + vec2(-6.0, 5.0)], stroke));
        }
        Kind::Intersection => {
            p.line_segment([at + vec2(-6.0, -6.0), at + vec2(6.0, 6.0)], stroke);
            p.line_segment([at + vec2(-6.0, 6.0), at + vec2(6.0, -6.0)], stroke);
        }
        Kind::Centre => {
            p.circle_stroke(at, 6.0, stroke);
        }
        // A right angle's foot: a line, and one standing square on it.
        Kind::Perpendicular => {
            p.line_segment([at + vec2(-7.0, 5.0), at + vec2(7.0, 5.0)], stroke);
            p.line_segment([at + vec2(0.0, 5.0), at + vec2(0.0, -6.0)], stroke);
        }
        Kind::Nearest => {
            p.add(Shape::closed_line(vec![at + vec2(0.0, -6.0), at + vec2(6.0, 0.0), at + vec2(0.0, 6.0), at + vec2(-6.0, 0.0)], stroke));
        }
        // A scan's point: a cross, upright, round a dot.
        Kind::Point => {
            p.line_segment([at + vec2(-7.0, 0.0), at + vec2(7.0, 0.0)], stroke);
            p.line_segment([at + vec2(0.0, -7.0), at + vec2(0.0, 7.0)], stroke);
            p.circle_filled(at, 2.5, canvas_pal().accent);
        }
        // A quarter of a round, its corner on the point.
        Kind::Quadrant => {
            let arc: Vec<Pos2> = (0..=8)
                .map(|k| f32::from(k as u8) * std::f32::consts::FRAC_PI_2 / 8.0)
                .map(|a| at + vec2(-9.0 + 12.0 * a.cos(), 6.0 - 12.0 * a.sin()))
                .collect();
            p.add(Shape::line(arc, stroke));
            p.line_segment([at + vec2(-9.0, 6.0), at + vec2(3.0, 6.0)], stroke);
            p.line_segment([at + vec2(-9.0, 6.0), at + vec2(-9.0, -6.0)], stroke);
        }
        // A round, and the line touching it on top.
        Kind::Tangent => {
            p.circle_stroke(at + vec2(0.0, 5.0), 5.0, stroke);
            p.line_segment([at + vec2(-8.0, 0.0), at + vec2(8.0, 0.0)], stroke);
        }
        Kind::Anchor => {
            p.circle_stroke(at, 6.0, stroke);
            p.circle_filled(at, 2.0, canvas_pal().accent);
        }
        Kind::Angle => {
            p.circle_filled(at, 3.0, canvas_pal().accent);
        }
        Kind::Free => {
            p.rect_stroke(Rect::from_center_size(at, vec2(8.0, 8.0)), 0.0, stroke, StrokeKind::Middle);
        }
    }
    if !matches!(kind, Kind::Free | Kind::Angle) {
        tag(p, at + vec2(12.0, 14.0), Align2::LEFT_TOP, name);
    }
}

#[cfg(test)]
mod text_carrier_tests {
    use super::*;

    #[test]
    fn text_carrier_canvas_shapes_match_fallback() {
        let mut s = bimcraft_core::engine::Session::new();
        let id = s.execute("text", &json!({"text":"AV note", "at":[0,0]})).unwrap()["id"].as_u64().unwrap();
        let d = render::plan(&s.model, 100000, 400, 300);
        let text = d.prims.iter().find(|p| matches!(p, Prim::Text { .. })).unwrap();
        let Prim::Text { fallback, .. } = text else { panic!("no text") };
        let clip = Rect::from_min_max(pos2(180.0, 130.0), pos2(230.0, 180.0));
        for (selected, hovered) in [(HashSet::new(), None), (HashSet::from([id]), None), (HashSet::new(), Some(id))] {
            let shapes = |prims: &[Prim]| {
                let mut out = Vec::new();
                for p in prims {
                    paint_prim(
                        &mut |s| out.push(s),
                        clip,
                        Place::at(Pos2::ZERO),
                        (p, Some(id), render::Part::Text),
                        &selected,
                        hovered,
                        false,
                        &mut [].iter(),
                    );
                }
                out
            };
            let actual = shapes(std::slice::from_ref(text));
            assert!(!actual.is_empty());
            assert_eq!(actual, shapes(fallback));
        }
    }
}
