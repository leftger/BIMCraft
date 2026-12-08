//! BIMCraft's desktop front end, in egui: a thin shell over the core's [`Session`]. Panels read
//! the session's model and change it only through [`Session::execute`], so the desktop, the CLI,
//! scripts and agents share one set of commands, rules and undo history. The layout is Revit's:
//! the Quick Access Toolbar over the ribbon's tabs, a contextual Modify tab for the tool or the
//! selection, the Options Bar, Properties over the Project Browser on the left, views in tabs
//! (plans, the 3D view, schedules), and the tool's prompt in the status bar.

use crate::popup::Modal;

use bimcraft_i18n::msg;

mod adaptive_editor;
mod adaptive_place;
mod adaptive_view;
mod assistant;
mod background;
mod background_grid;
pub mod bench;
mod browser;
mod cad;
mod camera;
mod canvas;
mod capture;
mod classification;
mod clipboard;
mod clouds;
mod codes;
mod context;
mod contour;
pub mod control;
mod coordinates;
pub mod cowork;
mod curtain;
mod dialog;
mod dimtypes;
mod display;
mod dock;
mod draw;
mod editor;
mod electrical;
mod export;
mod favorites;
mod fillpatterns;
mod filter;
mod find;
mod finishes;
mod fly;
mod footer;
mod framing_diagram;
mod framing_members;
mod framing_ui;
mod gpu;
mod halftone;
mod plugin_form;
mod plugin_panels;
mod printsets;
mod profile;
mod publisher;
mod railingtype;
mod rehost;
mod stairgrips;
mod stairtype;
mod studio;
mod viewrange;
pub use gpu::limits_for;
mod asset_manager;
mod coordination;
mod graphics;
mod gridtypes;
mod groups;
pub use bimcraft_ui_gpu::guide_refs;
mod headingui;
pub use bimcraft_ui_base::icons;
mod image_grips;
mod inquiry;
pub mod lang;
mod leveltypes;
mod linestyles;
mod lineweights;
mod links;
mod manage_links;
mod markdown;
mod materials;
mod mep;
mod mesh;
mod minimap;
mod motion;
mod notes;
mod objectstyles;
mod opening;
mod orbit;
mod own_window;
pub use bimcraft_ui_base::pacing;
mod panelsched;
mod paper;
mod parameters;
mod phasing;
mod plugins;
mod popup;
mod presets;
pub mod project_templates;
mod project_units;
mod projectinfo;
mod properties;
mod purge;
mod pyaddins;
mod rebar_detail;
pub mod recent;
mod reinforce;
pub use bimcraft_ui_base::renames;
mod retained;
pub mod revit;
mod ribbon;
mod roof_edges;
mod scale;
mod script;
mod section;
mod section_box;
pub use bimcraft_ui_gpu::section_worker;
mod sectiontypes;
pub mod settings;
mod shape;
pub mod shortcuts;
mod sketch;
mod sketch3d;
pub mod software;
pub use bimcraft_ui_gpu::spacemouse;
mod spots;
mod standards;
mod start;
mod steel;
mod structure;
mod style;
mod swap;
mod table_edit;
mod takeoff;
mod templates;
#[cfg(test)]
mod tests;
mod titlebar;
mod titleblocks;
mod triad;
mod typeprops;
mod underlay;
mod updates;
pub use bimcraft_ui_gpu::view_worker;
pub mod window;
mod workplane;
mod zoom;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use bimcraft_core::dims::Placing as DimMode;
use bimcraft_core::engine::{self, Session};
use bimcraft_core::files;
use bimcraft_core::geom::P2;
use bimcraft_core::model::{CEILING_HEIGHT, DimKind, Element, Id, Justify, LeaderKind, Location, Model, Reference, RoomArea, STAIR_WIDTH};
use bimcraft_core::snap::{Kind as Snap, Snaps};
use bimcraft_core::units::Units;
use bimcraft_core::{element_json, render, schedule, stairs};
use egui::containers::menu::{MenuButton, SubMenuButton};
use egui::{
    Align, Align2, Area, CentralPanel, Color32, ComboBox, Context, CornerRadius, Event, FontId, Frame, Grid, Id as UiId, Key,
    KeyboardShortcut, Layout, Margin, Modifiers, Order, Panel, Popup, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder, ViewportCommand, WidgetInfo, WidgetType, pos2, vec2,
};
use serde_json::{Value, json};

use bimcraft_core::language::Language;
mod autosave;
use icons::Icon;
use lang::{Lang, t, tf};
use ribbon::panel;
use style::pal;

/// A view: what the middle of the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    /// A level's floor plan.
    Plan(Id),
    /// A level's reflected ceiling plan.
    Ceiling(Id),
    /// The default 3D view, `{3D}`.
    View3D,
    /// A section's or an elevation's view.
    Section(Id),
    /// A sheet: paper with a title block, and views placed on it.
    Paper(Id),
    /// One of the schedules every project has, by its category (`schedule::VIEWS`): the project's
    /// own once it's changed.
    Schedule(&'static str),
    /// Another schedule of the project's, by id.
    Table(Id),
    /// A view of an open family document: its {3D} (none), or a plan or an elevation (`editor/tabs.rs`).
    Family(editor::tabs::DocId, Option<bimcraft_core::family::views::Which>),
}

/// What clicks on the plan do.
#[derive(Clone, Debug, PartialEq)]
pub enum Tool {
    /// Select the element under the cursor.
    Modify,
    /// Rehost the selected ordinary opening by picking another straight wall in a plan.
    PickNewHost,
    /// The points of the wall chain clicked so far.
    Wall(Vec<P2>),
    Door,
    Window,
    Room,
    /// Room separation lines, one a click from the point before: the last point clicked, while the chain goes on.
    RoomSeparator(Option<P2>),
    /// The Options Bar asks for the new level's elevation.
    Level,
    /// The grid's start, once clicked.
    Grid(Option<P2>),
    /// A reference plane's start, once clicked: two clicks draw an upright plane through them.
    ReferencePlane(Option<P2>),
    /// Move the selection: its base point, once clicked.
    Move(Option<P2>),
    /// Place grid lines on a curtain wall: hover to see where, click to place, Esc to stop.
    CurtainGrid {
        wall: Id,
        way: bimcraft_core::curtain::GridWay,
    },
    /// Take stretches of a curtain wall's grid lines off, or put them back: hover to see which, click, Esc to stop.
    CurtainSegment {
        wall: Id,
    },
    /// Copy the selection: its base point, once clicked.
    Copy(Option<P2>),
    /// Paste from Clipboard: what's pasted follows the cursor until a click puts it down (`clipboard.rs`).
    Paste,
    /// Aligned to Picked Level: a click on a level line in a section or an elevation pastes onto it.
    PickLevel,
    /// Rotate the selection about `centre`: the start of the angle, once clicked; with `place`, the
    /// next click moves the centre.
    Rotate {
        centre: P2,
        start: Option<P2>,
        place: bool,
    },
    /// Rotate Project North: the whole model about `centre` (the Project Base Point at first), as Rotate turns a
    /// selection, and every location's angle back by as much, so nothing moves in the world.
    RotateNorth {
        centre: P2,
        start: Option<P2>,
        place: bool,
    },
    /// Specify Coordinates at a Point: the point the shared coordinates typed in the Location window are at, picked in the
    /// view (snapped) while the window steps aside.
    SpecifyPoint,
    /// The rectangle an export is cut to, drawn in the view while the Export dialog steps aside: its first corner, once
    /// clicked, in the view's own coordinates.
    ExportRegion(Option<P2>),
    /// Acquire Coordinates: the link or CAD drawing clicked gives the project its shared coordinates.
    Acquire,
    /// Scale the selection's annotation, CAD drawings, images and PDFs: how (`scale.rs`), then the point that stays or two
    /// points and the length between them.
    Scale(scale::Step),
    /// Mirror the selection across a line picked, or with `draw`, a line drawn from `start`.
    Mirror {
        draw: bool,
        start: Option<P2>,
    },
    /// Line an element up with a reference line, once picked.
    Align(Option<(P2, P2)>),
    /// Trim or extend two walls to a corner: the first wall, and where it was picked.
    Trim(Option<(Id, P2)>),
    /// Trim/Extend Single or Multiple Elements: the boundary, once picked; then each line clicked goes to it (with `many`,
    /// until Esc; else one, and the boundary is picked again).
    TrimTo {
        boundary: Option<Id>,
        many: bool,
    },
    /// Add Vertex, or with `delete` Delete Vertex: on each line clicked, where it was clicked.
    Vertex {
        delete: bool,
    },
    /// Split the wall picked.
    Split,
    /// Copy (or move) the wall picked to the cursor's side, by the Options Bar's distance.
    Offset,
    /// Take the element picked down in the phase of the view on screen, or, if it comes down in it already, back up.
    Demolish,
    /// Draw the edge clicked in the Options Bar's line style, in this view only, as Revit's Linework does.
    Linework,
    /// Place Detail Group: the Options Bar's group type where clicked.
    DetailGroup,
    /// Place Model Group: the Options Bar's model group type where clicked, on the view's level.
    ModelGroup,
    /// Repeating Detail: the Options Bar's group along a line, its start once clicked.
    RepeatingDetail(Option<P2>),
    /// Lay the material in the Options Bar over the face clicked in the 3D view, as Revit's Paint does.
    Paint,
    /// Take the paint off the face clicked in the 3D view.
    Unpaint,
    /// An aligned or linear dimension, laid as its mode says: the references and points picked so far. A click away from
    /// any places it.
    Dimension(DimMode, Vec<Reference>),
    /// An angular dimension: the lines picked so far, two that meet; then a click where its arc goes.
    Angular(Vec<Reference>),
    /// A radial, diameter or arc length dimension: what round was picked (an arc length's, then two points on its arc, if
    /// it measures part of it), then a click toward where it goes.
    Round(DimKind, Vec<Reference>),
    /// A text note where clicked, saying what the Options Bar says.
    Text,
    /// A table where clicked on a sheet, its cells then edited in its dialog.
    Table,
    /// A legend of a category's types where clicked on a sheet.
    Legend,
    /// A numbered note block where clicked on a sheet.
    NoteBlock,
    /// A spot elevation where clicked.
    Spot,
    /// A spot slope where clicked: how steeply the floor's or roof's top falls there.
    SpotSlope,
    /// A spot coordinate: the point it reads, once clicked; the next click ends its leader.
    SpotCoordinate(Option<P2>),
    NorthArrow,
    /// A ruler laid between two points: the first, once clicked.
    Measure(Option<P2>),
    /// Tag the door or window clicked.
    Tag,
    /// A section: its start, once clicked.
    Section(Option<P2>),
    /// A detail view's fragment: its first corner, once clicked, on a plan, a section or an elevation.
    DetailView(Option<P2>),
    /// An elevation, looking at the side of the building clicked beside.
    Elevation,
    /// A camera: the point its eye stands at, once clicked; then its target. The eye and target heights
    /// are the Options Bar's over the plan's level (Revit's Camera tool).
    Camera(Option<P2>),
    /// A column where clicked.
    Column,
    /// A run (a beam, a pipe, a conduit…, by category, as `beam` and `pipe` name them): its first point, once clicked.
    Run(&'static str, Option<P2>),
    /// A framing member placed by two clicks in a plan (`framing_ui`): its section, where it belongs, and the start once
    /// clicked.
    Member(crate::framing_ui::MemberPlacement),
    /// A structural column or an isolated footing (`structuralcolumn`, `footing`) where clicked.
    Stand(&'static str),
    /// A family's type where clicked: the one picked, turned by Space.
    Component,
    /// A fixture or a device of one tab's kinds (`mep::FIXTURES`, by key) where clicked: the family picked among the
    /// families of those kinds, turned by Space.
    Fixture(&'static str),
    /// A stair: the points clicked, its start and where its first run ends; the next click, which
    /// way its next run turns from the landing.
    Stair(Vec<P2>),
    /// A ramp, clicked as a stair is.
    Ramp(Vec<P2>),
    /// A railing's path, as clicked so far; with none, a click on a stair or a ramp puts one down
    /// each side.
    Railing(Vec<P2>),
    /// A roof by footprint: Boundary Line at once, its outline drawn from nothing, on the level above the plan's.
    Roof,
    /// A roof by extrusion, on the level above: its line's start and end, as clicked; the next
    /// click, how far across it's swept.
    ExtrusionRoof(Vec<P2>),
    /// A dormer where a roof's slope is clicked.
    Dormer,
    /// The roof footprint edge clicked stands upright, a gable end, or slopes again.
    GableEdge,
    /// Attach the selected walls' tops (or, as the Options Bar says, their bases) to the roof or
    /// floor picked.
    Attach,
    /// A floor under the walls of the plan's level.
    Floor,
    /// A ceiling in the room clicked, out to its walls' faces.
    Ceiling,
    /// A shaft opening: its first corner, once clicked.
    Shaft(Option<P2>),
    /// A mass: the corners of its footprint, as clicked so far.
    Mass(Vec<P2>),
    /// A detail line in the Options Bar's line style: its points, as clicked so far.
    DetailLine(Vec<P2>),
    /// The selected floor's slope arrow: its tail, once clicked.
    SlopeArrow(Option<P2>),
    /// Shape Editing's Modify Sub Elements: a point of the selected floor's shape, a corner, or both ends of an edge picked,
    /// to the Options Bar's elevation.
    ModifySubElements,
    /// Shape Editing's Add Point: a point on the selected floor's top at the Options Bar's elevation.
    AddPoint,
    /// Shape Editing's Add Split Line: a crease across the selected floor's top; its first end, once clicked.
    AddSplitLine(Option<P2>),
    /// Sketch mode's Draw panel: the points clicked so far of the shape it draws (Line: since the last loop closed).
    SketchLine(Vec<P2>),
    /// Sketch mode's Pick Walls: a line along each wall clicked.
    SketchPick,
    /// Fill Patterns' New Pattern > Custom: the tile's corners, the first once clicked (the lines are picked already).
    PatternCorner(Option<P2>),
}

/// Why the last command failed, shown in a box over the view.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub text: String,
    pub error: bool,
}

/// A snap override typed as a shortcut, for the next point picked: Revit's SE, SM, SI, SC, SP and
/// SN (that snap alone), and SO (none).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Once {
    Only(Snap),
    Off,
}

/// The ribbon's tabs. `Context` is the contextual Modify tab of the tool or the selection.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Architecture,
    Structure,
    Plumbing,
    Electrical,
    Lightning,
    Data,
    Insert,
    Annotate,
    Massing,
    Collaborate,
    View,
    Manage,
    /// The user's Python scripts: the Player, and the buttons made of them.
    PyAddins,
    Modify,
    Context,
    /// A tab a plugin declared, by its place in [`BimApp::plugin_tabs`].
    Plugin(usize),
}

/// A key for the tab, for the frame data egui keeps between frames: a plain sort in reading order.
fn tab_key(tab: Tab) -> u64 {
    match tab {
        Tab::Architecture => 0,
        Tab::Structure => 1,
        Tab::Plumbing => 2,
        Tab::Electrical => 3,
        Tab::Lightning => 4,
        Tab::Data => 5,
        Tab::Insert => 6,
        Tab::Annotate => 7,
        Tab::Massing => 8,
        Tab::View => 9,
        Tab::Manage => 10,
        Tab::Modify => 11,
        Tab::Context => 12,
        Tab::Collaborate => 13,
        Tab::PyAddins => 14,
        Tab::Plugin(i) => 100 + i as u64,
    }
}

/// A step that would drop unsaved changes, waiting on the user.
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    Recover(bimcraft_core::autosave::Backup),
    /// An empty project.
    New,
    /// A new project from the template at the path (`project_templates.rs`).
    Template(PathBuf),
    Open,
    /// The sample house, as a project nobody has saved ([`bimcraft_core::sample::SAMPLE`]).
    Sample,
    /// A file the system asked to open ([`OsEvent::Open`]).
    OpenPath(PathBuf),
    Close,
    /// Close, so the installer can replace the program, and start it again updated.
    Update,
}

/// What the system asks of the app from outside its window. macOS sends a file Finder, the Dock or
/// Open With opens, and Quit from the Dock, as Apple events rather than as arguments; the front end
/// hands them over through [`BimApp::os_events`].
#[derive(Clone, Debug, PartialEq)]
pub enum OsEvent {
    Open(PathBuf),
    Quit,
}

/// The schedules: the category `schedule` takes, and the view's name.
pub(crate) const SCHEDULES: [(&str, &str); 7] = schedule::VIEWS;

/// Ribbon buttons that pick tools: icon, label, tooltip, tool.
type Tools<'a> = &'a [(Icon, &'a str, &'a str, Tool)];

/// The Modify panel's small buttons: icon, label, tooltip, the tool (none for Delete), enabled.
type Buttons<'a> = &'a [(Icon, &'a str, &'a str, Option<Tool>, bool)];

/// The desktop's own two-letter shortcuts, which [`BimApp::shortcut`] takes before the commands'
/// aliases, and what Keyboard Shortcuts (KS) calls them.
const SHORTCUTS: [(&str, &str); 70] = [
    ("3D", "3D View"),
    ("MD", "Modify"),
    ("SB", "Floor: Structural"),
    ("RF", "Reinforce"),
    ("MM", msg!("Mirror Pick Axis")),
    ("DM", msg!("Mirror Draw Axis")),
    ("AL", msg!("Align")),
    ("OF", "Offset"),
    ("DW", "Demolish"),
    ("ZF", "Zoom to Fit"),
    ("ZE", "Zoom to Fit"),
    ("ZA", "Zoom to Fit"),
    ("TL", "Thin Lines"),
    ("CS", msg!("Create Similar")),
    ("PP", "Properties"),
    ("VP", "Properties"),
    ("NP", "Project Browser"),
    ("SA", "Select All Instances"),
    ("AG", msg!("Alignment Guides")),
    ("OG", msg!("Orthogonal Guides")),
    ("SE", msg!("Snap to Endpoints")),
    ("SM", msg!("Snap to Midpoints")),
    ("SI", msg!("Snap to Intersections")),
    ("SC", msg!("Snap to Centres")),
    ("SP", msg!("Snap to Perpendiculars")),
    ("SQ", msg!("Snap to Quadrants")),
    ("ST", msg!("Snap to Tangents")),
    ("SN", msg!("Snap to Nearest")),
    ("SO", msg!("Snaps Off")),
    ("SS", msg!("Turn Snap Override Off")),
    ("VV", "Visibility/Graphics"),
    ("VG", "Visibility/Graphics"),
    ("EH", "Hide Element"),
    ("VH", "Hide Category"),
    ("HH", msg!("Temporary Hide Element")),
    ("HC", msg!("Temporary Hide Category")),
    ("HI", msg!("Temporary Isolate Element")),
    ("IC", msg!("Temporary Isolate Category")),
    ("HR", msg!("Reset Temporary Hide/Isolate")),
    ("RH", "Reveal Hidden Elements"),
    ("EU", msg!("Unhide Elements")),
    ("UE", "Unhide Elements"),
    ("VU", "Unhide Category"),
    ("EO", msg!("Override Graphics by Element")),
    ("FT", "Filters"),
    ("VT", "View Templates"),
    ("PH", "Phasing"),
    ("DO", "Design Options"),
    ("WF", "Wireframe"),
    ("HL", "Hidden Line"),
    ("SD", "Shaded"),
    ("KS", "Keyboard Shortcuts"),
    // Revit has none for Manage > Location; BIMCraft's window of it.
    ("LO", msg!("Location")),
    ("AI", msg!("Assistant")),
    ("CW", msg!("Co-Work")),
    ("BX", "Section Box"),
    ("GD", "Graphic Display Options"),
    // Revit's fly has none; the 3D view's fly mode.
    ("FY", msg!("Fly Mode")),
    // Revit has none for its title blocks; no command or tool takes TB.
    ("TB", "Title Blocks"),
    // Revit has no building codes, and none of these for its stairs; letters it doesn't use.
    ("BC", "Building Codes"),
    ("CK", "Code Check"),
    ("TS", "Convert to Sketch"),
    ("SY", "Separate Storeys"),
    // Revit has no PyAddins: letters free in both, Reload as Load Scripts and Stop as eXit Script.
    ("PY", "Player"),
    ("RS", "Run Script"),
    ("LS", "Reload"),
    ("NS", "New Script"),
    ("XS", "Stop"),
    // Revit has no Classification Manager; CI is free there and here.
    ("CI", "Classification Manager"),
    // Revit has no Underlay Settings of this kind (its Underlay is a plan's range of levels); UD is free there and here.
    ("UD", "Underlay Settings"),
];

/// How far an arrow key nudges the selection on screen, in pixels, before [`nudge_step`] rounds it to a length.
const NUDGE_PX: f64 = 10.0;

/// The commands that make annotation in a plan, which `BimApp::run` puts in the ceiling plan when it is the view on screen.
const CEILING_ANNOTATION: [&str; 10] = [
    "dimension",
    "tag",
    "text",
    "spot",
    "spot_slope",
    "spot_coordinate",
    "detail_line",
    "filled_region",
    "detail_group",
    "repeating_detail",
];

/// The length an arrow key nudges by in a view of `scale` pixels a millimetre: [`NUDGE_PX`] pixels' worth, rounded down to 1, 2
/// or 5 times a power of ten, so a step reads as a round number at any zoom; a millimetre at the least.
pub(crate) fn nudge_step(scale: f64) -> f64 {
    let raw = NUDGE_PX / scale;
    if !raw.is_finite() || raw <= 1.0 {
        return 1.0;
    }
    let power = 10f64.powf(raw.log10().floor());
    let lead = raw / power;
    power
        * if lead >= 5.0 {
            5.0
        } else if lead >= 2.0 {
            2.0
        } else {
            1.0
        }
}

/// Removes the key events a shortcut took, so no other handler runs the same command. Matching is
/// on the event's logical key, its physical key and its exact modifiers.
pub(crate) fn consume_key_events(ctx: &Context, handled: &[(Key, Option<Key>, Modifiers)]) {
    if handled.is_empty() {
        return;
    }
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            !matches!(
                e,
                Event::Key { key, physical_key, pressed: true, repeat: false, modifiers, .. }
                    if handled.iter().any(|(k, p, m)| k == key && p == physical_key && m == modifiers)
            )
        })
    });
}

/// How long a letter typed without a modifier waits for the next one of its sequence (W for Wall): past it the letter is
/// forgotten, so a stray key never completes a pair much later.
pub(crate) const SEQUENCE_WAIT: f64 = 2.0;

/// The letters and digits typed this frame without Ctrl, Alt or Cmd, taken out of the frame's events, upper case: a
/// sequence is two or three of them, typed as Revit's are (`WA` for Wall), with or without Shift. They are read by their
/// physical key, so a Russian layout types the same sequences; the family document's own keys come this way. A key held
/// with Ctrl is no part of a sequence: it is the combination Keyboard Shortcuts gave it, or nothing at all.
pub(crate) fn sequence_letters(ctx: &Context) -> Vec<char> {
    ctx.input_mut(|i| {
        let events = std::mem::take(&mut i.events);
        let mut out = Vec::new();
        let mut kept = Vec::with_capacity(events.len());
        for event in events {
            match &event {
                Event::Key { key, physical_key, pressed: true, repeat: false, modifiers, .. }
                    if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd && !modifiers.command =>
                {
                    let name = physical_key.unwrap_or(*key).name();
                    let mut chars = name.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) if c.is_ascii_alphanumeric() => out.push(c.to_ascii_uppercase()),
                        _ => kept.push(event),
                    }
                }
                _ => kept.push(event),
            }
        }
        i.events = kept;
        out
    })
}

/// Every two-letter shortcut and what it does, as the registry's starting sequences. Tests use it
/// to check that every listed pair resolves.
#[cfg(test)]
fn shortcuts() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    for a in crate::shortcuts::registry().actions() {
        for k in &a.defaults {
            if !(k.len() == 2 && k.chars().all(|c| c.is_ascii_alphanumeric())) {
                continue;
            }
            // CL is Revit's for two different actions: the dialog lists both, and the context picks one.
            if *k != "CL" && out.iter().any(|(seen, _)| seen == k) {
                continue;
            }
            out.push((k, a.label));
        }
    }
    out
}

/// What an IFC import brought in, and the first few things it left out (the core's reasons, in
/// English).
fn import_note(file: &str, reply: &Value) -> String {
    let counts: Vec<String> = reply["elements"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(cat, n)| match n.as_u64().unwrap_or(0) {
            1 => format!("1 {}", lang::category(cat, false).to_lowercase()),
            n => format!("{n} {}", lang::category(cat, true).to_lowercase()),
        })
        .collect();
    let mut text = tf("Imported {}: {}.", &[file, &counts.join(", ")]);
    let skipped: Vec<&str> = reply["skipped"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !skipped.is_empty() {
        let more = match skipped.len().saturating_sub(3) {
            0 => String::new(),
            n => tf("; and {} more", &[&n.to_string()]),
        };
        text += &tf(" Left out: {}{}.", &[&skipped.iter().take(3).copied().collect::<Vec<_>>().join("; "), &more]);
    }
    if let Some([x, y]) = reply["moved"].as_array().map(Vec::as_slice) {
        text += &tf(" Moved {}, {} mm to bring it near the origin.", &[&x.to_string(), &y.to_string()]);
    }
    text
}

/// Elements' JSON (`element_json`) by id, and the model it was found in.
type KeptJson = (Weak<Model>, HashMap<Id, Arc<Value>>);

pub struct BimApp {
    pub session: Session,
    /// A scenario being run on the window (`bimcraft --bench`): it drives the window and times its frames.
    pub bench: Option<bench::Bench>,
    /// The window's own pacing of its frames where the system's vsync doesn't (Windows), on a software adapter, or to the user's
    /// limit (`pacing.rs`). None in the tests, which have no window.
    pub frames: Option<pacing::Pacer>,
    /// The user's limit on the frame rate (Settings > Performance), which the pacer follows.
    pub frame_limit: pacing::Limit,
    /// The software adapter the window draws on, where it has no graphics card (`pacing::software`): its name.
    pub software_adapter: Option<String>,
    /// What the user asked the window to be drawn on (Settings > Performance > Drawing), for the next start.
    pub draw_on: software::Drawing,
    /// Why this window is drawn on the processor (`software`), where it is.
    pub drawn_on_processor: Option<String>,
    /// The system's requests since the last frame, read once a frame. None where it sends none.
    pub os_events: Option<Box<dyn FnMut() -> Vec<OsEvent>>>,
    /// The window draws its own title bar (`titlebar.rs`): the desktop's `main` says so where the system lets it (Windows and
    /// Linux), unless `system_title_bar`, the user's ask for the system's (Settings > User Interface, kept in `settings.json`).
    pub own_title_bar: bool,
    pub system_title_bar: bool,
    /// Manage > Classification Manager, while it's open.
    classification: Option<classification::ClassificationManager>,
    /// The active view, which takes the tools: a tab of `views`, or one of `floating`.
    pub sheet: Sheet,
    pub tool: Tool,
    /// The selected elements, in the order they were picked.
    pub selection: Vec<Id>,
    pub status: Status,
    /// The interface's language: English unless told otherwise (the app asks the environment).
    pub lang: Lang,
    /// Where a font with Chinese glyphs comes from, when the window is put in Chinese.
    font_finder: lang::FontFinder,
    /// The views docked as tabs, and the one of them the views' area shows: the active view, unless that floats.
    views: Vec<Sheet>,
    front: Sheet,
    /// Views floating in windows of their own.
    floating: Vec<dock::FloatView>,
    /// Keys typed in a window of the app's own (a floating view) that nothing there took: the main window's next frame takes
    /// them as its own (`raw_input_hook`).
    forwarded: Vec<Event>,
    /// How the views' area is laid out: the tabbed view, columns and rows, or a tile of equal cells.
    arrange: dock::Arrange,
    /// The whole area the views take this frame, between the palettes and under their tab bar.
    views_rect: Rect,
    /// The views' area as this frame lays it out: the windows off the tab bar, and the pane the tabs show.
    placements: Vec<(Sheet, Rect)>,
    tab_pane: Rect,
    /// A view other than the active one is being drawn: it takes no clicks.
    passive: bool,
    /// A pick made on a schedule row, applied after every view has drawn, so one frame shows one selection.
    pending_pick: Option<(Vec<Id>, Modifiers)>,
    /// Each schedule row drawn this frame: its rectangle on screen and the elements it lists, so a click in a passive
    /// view can both make it active and pick the row.
    schedule_rows: Vec<(Sheet, Rect, Vec<Id>)>,
    /// Where the palettes are, and what is being dragged.
    docking: dock::Docking,
    dragging: Option<dock::Drag>,
    /// What a drag may land on, as drawn this frame: each stack's title (the palette it shows, and whether it floats),
    /// the views' tab bar and its tabs, and the docked view's drawing, along whose edges palettes dock; and the pointer, last
    /// seen.
    drop_headers: Vec<(dock::Palette, Rect, bool)>,
    tab_bar: Rect,
    /// How far down the view the tabs reach where they float over it (else the view's top): what floats over the view
    /// (the Options Bar) and what docks along it start below.
    tabs_foot: f32,
    tab_rects: Vec<(Sheet, Rect)>,
    work: Rect,
    pointer: Pos2,
    /// Where a floating window's title was taken from, from its corner.
    grab: egui::Vec2,
    /// The ribbon folded to its tabs (a tab's name double-clicked), and its tools shown under them for now (one clicked
    /// while folded); where its tabs end.
    ribbon_min: bool,
    ribbon_peek: bool,
    /// What High Contrast Point Clouds fills a view's scans with: the user's (Settings > Graphics), crimson at first.
    scan_contrast: [u8; 3],
    background_grid_dialog: Option<background_grid::GridDialog>,
    /// The underlay of the view on screen, made and kept on the card (`underlay.rs`).
    pub(crate) underlay: underlay::Layer,
    /// Underlay Settings, open for this view.
    pub(crate) underlay_dialog: Option<Id>,
    /// Underlay Settings' Move or Rotate, picking in the view.
    pub(crate) underlay_edit: Option<underlay::Edit>,
    /// A colour being picked in Underlay Settings, set once the hand lets go.
    pub(crate) underlay_color: Option<[u8; 3]>,
    /// What Underlay Settings' last change was refused for.
    pub(crate) underlay_error: Option<String>,
    /// Global grid snapping preference, independent of view graphics and templates.
    grid_snapping: bool,
    /// How guides and the live drawing's aids are drawn (Manage > Snaps): the refined look, or the classic one to compare it with.
    guide_style: style::GuideStyle,
    /// Whether Save and Save As write the project zipped (File > Settings > Files, the File menu): off, plain JSON.
    pub(crate) compressed_save: bool,
    /// Whether the 3D view's section box shows what it cuts filled (Settings > Performance): off, its faces are left hollow,
    /// which spares cutting the model each time the box moves.
    pub(crate) cut_fills_3d: bool,
    /// Select Elements by Face, in a family document's plans and elevations (`editor/selection.rs`): on, a
    /// face selects what it is of; off, only an edge does. The user's, kept in the settings file.
    pub(crate) select_by_face: bool,
    /// Drag Elements on Selection, beside it: on, a drag from the face of a form or a nested instance that isn't
    /// selected is that element's and selects it, where a face selects; off (at first), that face is a selection box's to
    /// begin in. The user's, kept in the settings file.
    pub(crate) drag_on_selection: bool,
    /// The key held with the primary button to orbit a 3D view (Settings > Graphics), for a hand with no middle button.
    pub(crate) orbit_modifier: crate::orbit::OrbitModifier,
    /// The origin marker on a plan, and the view's name in its corner (File > Settings): working aids, drawn on the screen and
    /// never in a drawing that is printed or exported.
    show_origin: bool,
    show_view_name: bool,
    /// Show units in values (File > Settings > Units): a dimensional value reads `12.34 m²` rather than `12.34`. The user's,
    /// kept in the settings file and never in the project.
    pub(crate) show_units: bool,
    ribbon_bottom: Pos2,
    /// The Compact layout (File > Settings): the bars and palettes flush to the edges, not floating cards.
    compact: bool,
    /// Which interface the window wears (File > Settings): BIMCraft's own, or Rev.
    profile: style::Profile,
    /// A preset's colours when dark, and the user's accent (Settings > User Interface > Theme).
    scheme: style::Scheme,
    accent: Option<[u8; 3]>,
    /// The user's own panel, canvas and text colours over any scheme (the same page).
    panel_colour: Option<[u8; 3]>,
    canvas_colour: Option<[u8; 3]>,
    text_colour: Option<[u8; 3]>,
    /// The category the Properties palette's filter narrows a selection of several to, and the selection it was picked for: a new
    /// selection drops it (`BimApp::palette_ids`).
    palette_filter: Option<(&'static str, Vec<Id>)>,
    /// What `element_json` says of the elements the palette has shown, of the model it was found in (`BimApp::elements_json`):
    /// the palette reads it every frame, and a component's room costs its level's room boundaries.
    palette_json: RefCell<Option<KeptJson>>,
    /// File > Settings, while open, at its page; the settings file, when the app was given one, and what it holds; the
    /// theme it asks for, put in force on the next frame.
    settings_page: Option<settings::Page>,
    /// Find (Ctrl+K), while it's open: what is typed in it.
    find: Option<String>,
    /// The project's scale, the tools and panels the user took out, whether Edit Tools is on, and the kept presets
    /// (`presets.rs`); with what Settings' preset name field holds and why the last save was refused.
    scale: presets::Scale,
    tools_hidden: BTreeSet<String>,
    /// The ribbon panels the user took out (`tab:<tab>/<panel>`): their tools stay in Find and in Edit Tools.
    panels_hidden: BTreeSet<String>,
    /// The panel keys the window has drawn, which the preset editor lists under their tabs.
    panel_keys: BTreeSet<String>,
    editing_tools: bool,
    presets: Vec<presets::Preset>,
    /// The preset last applied, which the title bar's chip names and marks: none until one is used.
    active_preset: Option<String>,
    /// The preset being edited, if its dialog is open: its draft is not the window until the preset is used.
    preset_editor: Option<presets::PresetEditor>,
    preset_name: String,
    preset_note: Option<String>,
    settings_path: Option<PathBuf>,
    settings_kept: Option<settings::Settings>,
    /// The window's size, kept and brought within its screen (`window.rs`).
    window: window::Tracker,
    theme_wanted: Option<egui::ThemePreference>,
    /// Keep drawing backgrounds light even when the interface is dark.
    light_canvas: bool,
    tab: Tab,
    /// Where the ribbon goes back to when the contextual tab goes.
    back: Tab,
    /// The type each placing tool uses, by category; the core's default when missing.
    types: BTreeMap<&'static str, String>,
    /// The family a door or window type picked belongs to (none: one of the project's own); by category.
    opening_families: BTreeMap<&'static str, String>,
    /// The Wall tool's top: `None` as the core does it (up to the next level up), `Some(None)`
    /// unconnected at `wall_height`, `Some(Some(level))` up to that level.
    wall_top: Option<Option<Id>>,
    wall_height: String,
    /// The Column tool's top, as `wall_top` and `wall_height` are the Wall tool's.
    column_top: Option<Option<Id>>,
    column_height: String,
    /// The Floor tool makes structural floors; the Beam tool's justification and height over the level; the footing tools'
    /// thickness and the height of their tops.
    floor_structural: bool,
    /// Pick Walls' Options Bar: whether a boundary line goes on a wall's core face (else its finish) and how far out
    /// from the face it lies, in the project's units. They last while the sketch is open.
    pub(crate) pick_core: bool,
    pub(crate) pick_offset: String,
    /// Pick Walls' line on the other side of its wall, as Space flips it: its face mirrored across the wall.
    pub(crate) pick_flip: bool,
    /// Walls' Outline: the line of the walls the contour follows (their centre line, their interior or their exterior
    /// face), which component of a wall that face is (its finish or its core) and how far out from it the line lies.
    pub(crate) outline_side: crate::sketch::OutlineSide,
    pub(crate) outline_core: bool,
    pub(crate) outline_offset: String,
    /// A centre-line outline offset to the outside of the loop, as Space turns it; by default it goes inside.
    pub(crate) outline_flip: bool,
    /// Walls' Outline asked for and its Options Bar open: the contour is made when DRAW is pressed there.
    pub(crate) outline_pending: bool,
    /// The walls picked for Walls' Outline: DRAW follows these alone, and with none it follows every wall of the level.
    pub(crate) outline_walls: BTreeSet<Id>,
    /// The sketch Line chain's first and last line indices while Offset draws it: corners are trimmed to meet.
    pub(crate) sketch_line_chain: Option<(usize, usize)>,
    run_justify: Justify,
    beam_offset: String,
    /// The Options Bar's justification and offset of the run tools not on screen, by category, and whose are.
    run_kept: BTreeMap<&'static str, (Justify, String)>,
    run_loaded: &'static str,
    footing_thickness: String,
    footing_top: String,
    /// The Stair tool's width; the Roof tool's slope, overhang and gable ends; the Roof by
    /// Extrusion tool's profile, a shed's rather than a gable's; the Dormer tool's width and height,
    /// and whether its front has a window.
    stair_width: String,
    /// The Stair tool's winders: how many treads a turn is made of, none for a landing.
    stair_winders: u32,
    /// How the Stair tool draws: along a line, straight or in arcs; a spiral about a centre; or riser by riser.
    stair_shape: StairShape,
    /// Whether the segment the Stair tool draws next is a landing, not a flight of steps.
    stair_landing: bool,
    /// What each segment drawn so far is: a landing, an arc, and how wide it was asked to be.
    stair_kinds: Vec<(bool, bool, Option<f64>)>,
    /// The Stair tool's top (none: the level above), its height when unconnected, and whether it stands on every level on
    /// the way.
    stair_top: Option<Option<Id>>,
    stair_height: String,
    stair_multistorey: bool,
    /// Whether the Stair tool keeps one tread depth the whole stair through (on as it starts), or lets each flight's
    /// treads stretch to end where it is drawn.
    pub(crate) stair_lock_going: bool,
    /// Whether the Stair tool draws a stair from its top down: the first click is where it arrives.
    pub(crate) stair_from_top: bool,
    /// The Stair tool's riser height and tread depth as typed: empty, the type's rules or the building code's.
    pub(crate) stair_riser: String,
    pub(crate) stair_tread: String,
    /// The nearest stair inside the rules to the one being drawn, while it is outside them: its riser, tread and width,
    /// which Tab takes.
    pub(crate) stair_offer: std::cell::Cell<Option<(f64, f64, f64)>>,
    /// Which way the Stair tool's spiral winds.
    stair_clockwise: bool,
    /// The Stair tool's location line, the line of the stair the clicks are on, and how far the stair stands from it.
    stair_line: bimcraft_core::model::StairLine,
    stair_offset: String,
    roof_slope: String,
    /// The scale being typed in the view control bar's Scale menu.
    scale_text: String,
    roof_overhang: String,
    roof_gable: bool,
    roof_shed: bool,
    dormer_width: String,
    dormer_height: String,
    dormer_window: bool,
    /// Stairs and ramps made with a railing down each side; the Ramp tool's top, width and slope.
    railings: bool,
    ramp_top: Option<Option<Id>>,
    ramp_height: String,
    ramp_width: String,
    ramp_slope: String,
    /// How the Ramp tool draws: along straight stretches or arcs, or round a centre; whether the next stretch is a landing;
    /// what each stretch clicked was (a landing, an arc, its slope); and which way a circular one winds.
    ramp_shape: RampShape,
    ramp_landing: bool,
    ramp_kinds: Vec<(bool, bool, f64)>,
    ramp_clockwise: bool,
    /// The line the Ramp tool draws along (its left edge, its middle or its right edge), and the unit its slope is typed in.
    pub(crate) ramp_line: bimcraft_core::model::StairLine,
    pub(crate) slope_unit: SlopeUnit,
    /// How the Ceiling tool's ceilings are; the Slope Arrow's slope; the Shaft tool's top.
    ceiling_height: String,
    floor_slope: String,
    /// Add Point's elevation: above the floor's top as it would be without its shape, or with `shape_absolute`, above its
    /// level; empty, the top's height where it's clicked.
    shape_z: String,
    /// What the Options Bar's elevations count from.
    pub(crate) shape_base: crate::shape::Base,
    /// Add Point's mode, as Revit's: along the surface as it is, `shape_offset` over it; else Absolute, at `shape_z` above
    /// the floor's level.
    pub(crate) shape_along: bool,
    pub(crate) shape_offset: String,
    /// The selected floor's shape point a drag under Modify Sub Elements holds, where it was.
    shape_grip: Option<P2>,
    /// The selected floor as a grip's drag would leave it, plan or 3D, while it's dragged: its creases drawn over it.
    pub(crate) shape_preview: Option<bimcraft_core::model::Floor>,
    /// What Modify Sub Elements has selected of the shaped floor's shape.
    pub(crate) shape_picked: Vec<crate::shape::Sub>,
    /// A shape point's height label clicked into a field: the point, and what's typed.
    pub(crate) shape_label_edit: Option<(P2, String)>,
    /// Where the plan drew the shape's height labels, last frame: a click there is the label's, not the tool's.
    pub(crate) shape_label_rects: Vec<egui::Rect>,
    shaft_top: Option<Option<Id>>,
    shaft_height: String,
    /// The Mass tool's top, as the Shaft tool's.
    mass_top: Option<Option<Id>>,
    mass_height: String,
    /// The Camera tool's eye and target heights over the plan's level, and its lens, as typed.
    camera_eye_height: String,
    camera_target_height: String,
    camera_lens: String,
    /// Each click ends a wall and starts the next; off, two clicks make one wall.
    chain: bool,
    /// The line the Wall tool's walls stand on.
    wall_location: Location,
    /// Attach Top/Base attaches bases.
    attach_base: bool,
    /// Thin Lines: every line one pixel wide.
    thin: bool,
    /// Move and Copy keep to horizontal and vertical.
    constrain: bool,
    /// Copy places copy after copy from the same base point.
    multiple: bool,
    /// The Options Bar's Rotate angle, Copy for Rotate and for Mirror, and Offset distance and Copy.
    angle: String,
    rotate_copy: bool,
    mirror_copy: bool,
    offset: String,
    offset_copy: bool,
    /// Tags placed with a leader.
    tag_leader: bool,
    /// The field the Tag tool's tags show; blank for the category's usual one.
    tag_label: String,
    /// What the Text tool writes.
    note_text: String,
    /// Notes written with a leader: the Text tool's first click is the point it reaches, kept here with its view.
    pub(crate) note_leader: bool,
    /// How that leader runs: straight, in two segments or curved.
    pub(crate) note_leader_kind: LeaderKind,
    pub(crate) note_arrow: Option<(Id, P2)>,
    /// The note being written on the canvas.
    note_edit: Option<notes::NoteEdit>,
    /// A table, legend or note block open in its editor.
    table_edit: Option<table_edit::TableEditor>,
    /// Text Type Properties, while it's open.
    text_type_dialog: Option<notes::TextTypeDialog>,
    dimension_type_dialog: Option<dimtypes::DimensionTypeDialog>,
    /// Spot Coordinate Type Properties, while it's open.
    spot_type_dialog: Option<spots::SpotTypeDialog>,
    /// Spot Elevation Type Properties, while it's open.
    spot_elevation_type_dialog: Option<leveltypes::SpotElevationTypeDialog>,
    /// Level Type Properties, while it's open.
    level_type_dialog: Option<leveltypes::LevelTypeDialog>,
    /// Section Type Properties, while it's open.
    section_type_dialog: Option<sectiontypes::SectionTypeDialog>,
    /// Elevation Type Properties, while it's open.
    elevation_type_dialog: Option<sectiontypes::ElevationTypeDialog>,
    /// The spot coordinate whose leader's end is being dragged.
    spot_grip: Option<Id>,
    /// The selected image's corner being dragged: the image, and which corner.
    pub(crate) image_grip: Option<(Id, usize)>,
    /// Insert > PDF's page picker, while a PDF of several pages waits for its page.
    pub(crate) pdf_page_box: Option<mesh::PdfPageBox>,
    curtain_editor: Option<curtain::CurtainEditor>,
    /// Edit Railing: a railing type's rails, posts, balusters and panel.
    railing_editor: Option<railingtype::RailingEditor>,
    /// Edit Hosts: the railing whose hosts are being picked, and whether a click adds one or takes one out.
    railing_hosts: Option<railingtype::HostEdit>,
    /// The one part of the selected railing Tab has gone to: what Properties and Delete then act on.
    railing_part: Option<(Id, bimcraft_core::model::PartAt)>,
    /// Go To View, while Edit Profile begun in a plan asks for a view that looks at the wall.
    go_to_view: Option<profile::GoToView>,
    /// The one part of the selected curtain wall Tab has gone to: what Properties and Delete then act on.
    curtain_part: Option<(Id, bimcraft_core::curtain::Address)>,
    /// With a mullion's whole grid picked, the other places on it.
    curtain_more: Vec<bimcraft_core::curtain::Address>,
    /// Where the Curtain Grid tool would place a line: the wall, how far, and the way.
    curtain_hover: Option<(Id, f64, bimcraft_core::curtain::GridWay)>,
    /// The part of the selected curtain wall a Tab would go to next, under the cursor.
    curtain_aim: Option<(Id, bimcraft_core::curtain::Address)>,
    /// The one framing member of the selected framed wall Tab has gone to, by its key: what Properties and Delete then act on.
    framing_member: Option<(Id, String)>,
    /// The framing member a Tab would go to next, under the cursor.
    framing_aim: Option<(Id, String)>,
    /// The stretch of a grid line Add/Remove Segments would take off or put back.
    curtain_segment_hover: Option<(Id, bimcraft_core::curtain::Address)>,
    /// The layout of the curtain wall a frame works with, kept while the model is the same.
    curtain_laid: curtain::Laid,
    /// The model the malformed curtain walls were last looked for in, those it had, and those being asked about.
    curtain_seen: Option<Arc<Model>>,
    curtain_known: std::collections::BTreeSet<Id>,
    curtain_asking: std::collections::BTreeSet<Id>,
    grid_type_dialog: Option<gridtypes::GridTypeDialog>,
    dimension_text_dialog: Option<dimtypes::DimensionTextDialog>,
    /// The line style the Detail Line tool draws in; blank for the project's Thin Lines.
    line_style: String,
    /// The Linework tool's line style: a style's name, or `<Invisible lines>` or `<By Category>` (in English).
    linework_style: String,
    /// The detail group type Place Detail Group places.
    group_type: String,
    /// The model group type Place Model Group places, and whether what it places is flexible.
    model_group_type: String,
    group_flexible: bool,
    /// Create Group's question for a selection that can't make one group: what each kind would take of it.
    group_split: Option<bimcraft_core::groups::Split>,
    /// Edit Group's Add or Remove, picking.
    group_pick: Option<groups::GroupPick>,
    /// A command refused because it would change a group from inside, while the window asks what to do with it.
    group_conflict: Option<groups::Conflict>,
    /// The Repeating Detail tool's spacing, as typed.
    repeat_spacing: String,
    /// The Detail Line tool's Chain: each click ends a line and starts the next; off, two clicks make one line.
    line_chain: bool,
    /// The shape each Draw panel draws, and the Options Bar's Sides, Radius and Offset.
    pub(crate) drawing: draw::Drawing,
    /// The project units the Options Bar's lengths were last written in.
    units: Units,
    /// A length typed while picking points: the listening dimension.
    pub(crate) typed_length: String,
    /// What each view hides or reveals for now (not the project's), and the model it is drawn from.
    temporary: HashMap<Sheet, footer::Temp>,
    shadow: Option<footer::Shadow>,
    /// Linked 3D View, while it's on: where the 3D view was before it floated beside the plan.
    linked_3d: Option<section_box::Was>,
    /// Link Model was asked for: its file dialog opens on the next frame, so a shortcut typed alone never waits on one.
    link_dialog: bool,
    /// Insert > Point Cloud was pressed: its file dialog opens this frame.
    cloud_dialog: bool,
    /// Bringing scan files in: the box, while it's open.
    cloud_box: Option<clouds::CloudBox>,
    /// Kinect capture bundle import box.
    capture_box: Option<capture::CaptureBox>,
    /// ODM photogrammetry import box.
    odm_box: Option<capture::OdmBox>,
    /// As-built deviation analysis & 3D heatmap box.
    deviation_box: Option<capture::DeviationBox>,
    /// Reality capture alignment & seating box.
    capture_align_box: Option<capture::CaptureAlignBox>,
    /// HomeMaker-style Easy Studio mode state.
    pub(crate) studio: studio::StudioState,
    /// Insert > Import CAD (false) or Link CAD (true) was pressed: its file dialog opens this frame.
    cad_dialog: Option<bool>,
    /// Bringing a CAD drawing in: the box, while it's open.
    cad_box: Option<cad::CadBox>,
    /// Link Model's box (its positioning), while it's open.
    pub(crate) link_box: Option<links::LinkBox>,
    /// A selected element's temporary dimension being typed: the element, which of its dimensions (a wall has one, a
    /// door or window two: from its wall's start, from its end), the length so far.
    dim_edit: Option<(Id, usize, String)>,
    /// The pointer is over a dimension's number, padlock, EQ or text button: the canvas leaves the click to it.
    over_dimension_control: bool,
    /// A number field was left by Esc: the key's own Esc handling must not clear the selection then.
    dim_edit_escaped: bool,
    /// Edit Dimension References, while it's on: the dimension, its references being picked, and where its line goes.
    dimension_refs_edit: Option<canvas::DimensionRefsEdit>,
    /// The dimension segment picked out of a chain, by Tab and a click: the dimension and which segment.
    dimension_segment: Option<(Id, usize)>,
    /// The segment Tab is stepping over now, highlighted until a click picks it.
    dimension_segment_hover: Option<(Id, usize)>,
    /// The reference of an element Tab is stepping over while a dimension is picked or its references are edited.
    dimension_reference_hover: Option<(Id, Reference)>,
    /// A selected wall's angle being typed: the wall, whether it turns about its start (else its
    /// end), the angle so far.
    angle_edit: Option<(Id, bool, String)>,
    /// The snaps in force (Manage > Snaps), and whether their dialog is open.
    snaps: Snaps,
    show_snaps: bool,
    /// An override of them for the next point picked, typed as a shortcut.
    snap_once: Option<Once>,
    /// The Measure tool's last ruler: where it starts and ends.
    measured: Option<(P2, P2)>,
    /// Tab pressed over the plan, taken from egui's focus keys: step the numbers a shape is typed by, or before its first
    /// point cycle what's under the cursor.
    tab_cycle: bool,
    /// Shift+Tab pressed over the plan: cycle the lines of the wall under the pointer, mid-chain or before the first point.
    face_cycle: bool,
    /// What a window handed over that `pace` kept back for the frames after the one it came in.
    held: Vec<Event>,
    /// The Keyboard Shortcuts dialog is open (KS); the Manage tab drops its Project Units menu open
    /// the next time it shows (UN).
    show_shortcuts: bool,
    /// The action bindings: several per action, chords and Revit-style sequences.
    pub shortcuts: shortcuts::Shortcuts,
    pub shortcuts_dialog: shortcuts::ShortcutsDialog,
    /// The user's named snapshots of the bindings, kept in `settings.json`; built-in presets are generated.
    pub shortcut_presets: Vec<shortcuts::ShortcutPreset>,
    /// The preset the current set came from: `builtin:<code>` or a user's name.
    pub active_shortcut_preset: Option<String>,
    /// Where the Options Bar was drawn last frame, for a view's navigation bar to keep clear of it (nothing when it isn't there).
    options_rect: Rect,
    canvas: canvas::Canvas,
    orbit: orbit::Orbit,
    /// Which 3D view the 3D tab shows: a view's id, or none for the default `{3D}` (made when it is first changed). Set by
    /// opening a camera view (`open_3d`), as Revit's 3D views each have their own tab.
    active_3d: Option<Id>,
    /// The graphics card the 3D view may be drawn on (Settings > Performance).
    card: gpu::Card,
    cut: section::Cut,
    minimap: minimap::Minimap,
    paper: paper::Papers,
    autosave: autosave::State,
    /// The palette field being typed in: element, field, text so far.
    edit: Option<(Id, String, String)>,
    /// The Level tool's elevation and name, as typed in the Options Bar.
    new_level: (String, String),
    /// The letters typed without a modifier, for the two- and three-key sequences (`WA` for Wall): one waits for the next
    /// ([`SEQUENCE_WAIT`]).
    typed: String,
    /// When the one letter in `typed` was typed, by the window's clock.
    typed_at: f64,
    pending: Option<Pending>,
    roof_slope_dialog: Option<properties::RoofSlopeDialog>,
    roof_edge_edit: Option<roof_edges::RoofEdgeEdit>,
    /// Whether the user chose not to save the project's changes: the next project open discards them instead of auto-saving.
    discard_open: bool,
    /// What Delete was asked to take while it asks whether rooms' floors and ceilings go with them.
    deleting_rooms: Option<Vec<Id>>,
    type_dialog: Option<properties::TypeDialog>,
    materials_dialog: Option<materials::MaterialsDialog>,
    family_dialog: Option<properties::FamilyDialog>,
    /// The Favorites window, while it's open; where the favorites file is, when the app was told (else the usual place).
    favorites_dialog: Option<favorites::FavoritesDialog>,
    /// The family documents open, each a tab or more beside the project's (`editor/tabs.rs`), and the next one's id.
    families: Vec<editor::tabs::FamilyDoc>,
    next_doc: u32,
    /// A family document being closed, asked about first while it has unsaved changes.
    doc_closing: Option<editor::tabs::Closing>,
    /// File > New, Open, Close or quitting, its family documents closed: the project's question next.
    after_documents: Option<Pending>,
    /// File > New > Family…'s dialog, while it is open: the category picked.
    pub(crate) new_family_dialog: Option<bimcraft_core::family::Category>,
    /// The family document was opened from the start page with no project behind it: closed, the start page comes back.
    pub(crate) family_from_home: bool,
    /// A family being loaded into the project, waiting on "Family Already Exists" (`editor::exists`).
    family_loading: Option<editor::exists::Loading>,
    /// What the last family load decided: how the project's family was overwritten, and its shared nested families.
    pub(crate) family_decided: Option<editor::exists::Decided>,
    favorites_path: Option<std::path::PathBuf>,
    /// The files File > Open Recent lists, and where they are kept (see [`BimApp::keep_recent_in`]; none until the app is told).
    recent: recent::Recent,
    recent_path: Option<std::path::PathBuf>,
    /// The templates New lists, and where they are kept (see [`BimApp::keep_templates_in`]; none until the app is told).
    templates: project_templates::Templates,
    templates_path: Option<std::path::PathBuf>,
    /// The New Project popup is up (`project_templates.rs`).
    new_project_popup: bool,
    /// Empty Project asks for the keyboard focus on the popup's first frame.
    new_project_focus: bool,
    /// The template picked in Settings > Templates.
    template_picked: Option<usize>,
    /// The start page: up when the window opens on no project, and from the quick access bar's Home.
    home: start::Home,
    parameter_manager: Option<parameters::ParameterManager>,
    schedule_dialog: Option<properties::ScheduleDialog>,
    /// Visibility/Graphics, Filters and View Templates, while they're open.
    vg_dialog: Option<graphics::VgDialog>,
    filters_dialog: Option<graphics::FiltersDialog>,
    templates_dialog: Option<templates::TemplatesDialog>,
    /// Phasing and Design Options, while they're open, and the design option (`set: option`) new
    /// elements are made in: none is the main model.
    phasing_dialog: Option<phasing::PhasingDialog>,
    /// Graphic Display Options (GD), while open.
    display_dialog: Option<display::DisplayDialog>,
    background_dialog: Option<background::BackgroundDialog>,
    /// View Range (a plan's Properties, Edit…), while open.
    view_range_dialog: Option<viewrange::RangeDialog>,
    /// Manage > Annotation Settings > Halftone/Underlay, while open.
    halftone_dialog: Option<halftone::HalftoneDialog>,
    project_info_dialog: Option<projectinfo::ProjectInfoDialog>,
    project_units: Option<project_units::ProjectUnitsDialog>,
    /// Structure > Reinforce, while open, and what was typed in it for each kind of host.
    reinforce_dialog: Option<reinforce::ReinforceDialog>,
    /// Structure > Framing's framing_system, framing_members, framing and timber_framing dialogs, while open.
    framing_dialog: Option<framing_ui::FramingDialog>,
    steel_dialog: Option<steel::SteelDialog>,
    detail_dialog: Option<rebar_detail::DetailDialog>,
    reinforce_kept: BTreeMap<reinforce::Form, BTreeMap<&'static str, String>>,
    /// The slot picked in the panel schedule on screen.
    panel_slot: Option<u32>,
    /// Manage > Line Weights, while open.
    line_weights_dialog: Option<lineweights::LineWeightsDialog>,
    /// Manage > Object Styles, while open.
    object_styles_dialog: Option<objectstyles::ObjectStylesDialog>,
    /// Manage > Line Styles, while open.
    line_styles_dialog: Option<linestyles::LineStylesDialog>,
    /// View > Title Blocks, while open.
    title_blocks_dialog: Option<titleblocks::TitleBlocksDialog>,
    fill_patterns_dialog: Option<fillpatterns::FillPatternsDialog>,
    /// Sketch mode: the lines of an outline being drawn, until Finish or Cancel.
    pub sketch: Option<sketch::Sketch>,
    /// The project the window is on (its `uid`, which a project keeps for life): one put in the session's place meanwhile is
    /// another, and everything held of the first (a sketch, a dialog's draft, the views open) is of nothing.
    project: u64,
    /// How wide the ribbon's Mode panel was last drawn, to stand it at the ribbon's right end.
    mode_width: f32,
    /// Manage > Technical Standards, while open.
    standards_dialog: Option<standards::StandardsDialog>,
    /// Manage > Building Codes, while open.
    codes_dialog: Option<codes::CodesDialog>,
    /// The stair whose findings against the building code are shown in a window.
    code_findings: Option<Id>,
    /// The plugins of the user's folder, the tabs they put on the ribbon, and the Plugins window while it is open.
    pub(crate) plugins: bimcraft_plugin::Plugins,
    pub(crate) plugin_tabs: Vec<bimcraft_plugin::RibbonTab>,
    pub(crate) plugins_dialog: bool,
    /// A report a plugin's function asked the window to show, while it is open.
    pub(crate) plugin_report: Option<plugins::PluginReport>,
    /// A plugin's function whose path the user is choosing in the system's dialog: its command, and the parameters with
    /// the path left to set. Running a function is one click on the ribbon, and a function that needs a file asks for
    /// it there.
    pub(crate) plugin_pick: Option<(String, serde_json::Map<String, serde_json::Value>)>,
    /// The values and the answer of each plugin's panel, by the palette's name (`plugin:<plugin id>:<panel id>`): kept while
    /// the window is open, and never written to the project or the settings file.
    pub(crate) plugin_panel_states: std::collections::BTreeMap<String, crate::plugin_panels::PluginPanelState>,
    /// The form a plugin function's `params` make, by the command's id: its values stay while the window is open.
    pub(crate) plugin_forms: std::collections::BTreeMap<String, plugin_form::PluginForm>,
    /// The command whose form is open in a dialog.
    pub(crate) plugin_form_open: Option<String>,
    /// The folder being read on a thread of its own, so the first frame isn't kept waiting by it.
    plugins_job: Option<std::sync::mpsc::Receiver<bimcraft_plugin::Plugins>>,
    /// Manage > Coordinates, while it is open.
    coordinates_dialog: Option<coordinates::CoordinatesDialog>,
    /// How the Survey Point goes when it's dragged, moved or typed in Properties: clipped (the point alone, the world staying)
    /// or unclipped (the shared coordinates with it), as Revit's clip says.
    pub(crate) survey_moves: bimcraft_core::coordinates::Move,
    options_dialog: Option<phasing::OptionsDialog>,
    purge_dialog: Option<purge::PurgeDialog>,
    pub(crate) manage_links: Option<manage_links::ManageLinks>,
    coordination: Option<coordination::Coordination>,
    pub(crate) asset_manager: Option<asset_manager::AssetManager>,
    /// Manage > Select by ID and IDs of Selection, while open.
    select_by_id: Option<inquiry::SelectById>,
    /// A change of type that would make walls on a line inside them curtain walls, waiting on which face to put the line on.
    pub(crate) curtain_location: Option<serde_json::Value>,
    /// Manage > Run Script, while open.
    run_script: Option<script::RunScript>,
    /// The Work Plane dialog's draft, while it's open or picking its points in the 3D view.
    work_plane: Option<workplane::Draft>,
    /// The Work Plane dialog's Show (T12): the 3D view's work plane drawn as a grid whether or not it is being set.
    pub(crate) show_work_plane: bool,
    ids_of_selection: Option<inquiry::IdsOfSelection>,
    selection_filter: Option<filter::SelectionFilter>,
    /// What was last put on the clipboard.
    pub copied: Option<String>,
    /// What Copy to Clipboard last kept, for a paste the system clipboard has nothing of BIMCraft's for.
    pub(crate) clip_text: Option<Arc<str>>,
    /// The clipboard Paste from Clipboard or Aligned to Picked Level places, while its tool is on.
    pub(crate) pasting: Option<clipboard::Pasting>,
    /// What the right-click menu (or a family tab's Find) asked of the clipboard, for the next frame.
    pub(crate) clip_request: Option<clipboard::Request>,
    /// What Copy to Clipboard last kept on a family tab (`editor/clipboard.rs`): the window's, so it outlives views and tabs.
    pub(crate) family_clip: Option<editor::clipboard::Held>,
    /// A paste the ribbon asked the system clipboard's text for, when, and on which tab (a family document's, or none: the
    /// project's).
    pub(crate) paste_asked: Option<(clipboard::PasteMode, f64, Option<editor::tabs::DocId>)>,
    /// Aligned to Selected Levels' or Selected Views' list, while it's open.
    pub(crate) paste_choose: Option<clipboard::Choose>,
    /// Ctrl+V's question in a 3D view, while it's asked: the clipboard it would paste.
    pub(crate) paste_where: Option<clipboard::Pasting>,
    /// Scale's popups: how it scales, the percentage and the length typed.
    pub(crate) scaling: scale::Options,
    active_option: Option<String>,
    /// The Renovation palette's status of the work new elements are drawn in (existing, demolished, new); none follows
    /// the view, as the tools always have. The window's, not the project's: `made_in` gives it to each command.
    pub(crate) drawn_as: Option<bimcraft_core::phasing::Status>,
    new_schedule: Option<properties::NewSchedule>,
    /// The Material Takeoff dialog, while it's open.
    new_takeoff: Option<takeoff::NewTakeoff>,
    /// The material the Paint tool lays; the first of the library's while it isn't one it has.
    paint_material: String,
    /// The family and type the Component tool places, as picked, and how far it's turned, degrees.
    component: Option<(String, String)>,
    component_angle: f64,
    /// Hinge hand for this run of the Door tool. Facing follows the pointer.
    door_flip_hand: bool,
    rehost: Option<rehost::Pending>,
    /// Face for this run of the Window tool, over the one the pointer's side picks.
    window_flip_facing: bool,
    /// An adaptive component's points clicked so far, in the project, before the last one places it.
    pub(crate) adaptive_clicks: Vec<[f64; 3]>,
    /// An adaptive instance's grip being dragged in a plan: the instance, and its point's number.
    pub(crate) adaptive_grip: Option<(Id, u32)>,
    /// The Component tool's Placement Plane for a work plane-based family: a reference plane of the project, by GUID; none,
    /// the view's level.
    placement_plane: Option<bimcraft_core::ids::Guid>,
    /// The Component tool's Place on Face for a work plane-based family: a click places it on the face under it (in plan a
    /// floor's or a roof's top, in a ceiling plan a ceiling's underside, in the 3D view any face that hosts).
    pub(crate) place_on_face: bool,
    /// The Component tool's Rotate after placement: each component placed is selected and Rotate starts about its point.
    rotate_after: bool,
    /// The Properties palette's folded groups.
    collapsed: BTreeSet<&'static str>,
    /// A sheet whose Size is Custom… in Properties, even while its size is still a named one.
    sheet_custom: Option<Id>,
    /// The names of Properties' groups a project's parameters make, kept for `collapsed`.
    collapse_keys: Vec<&'static str>,
    /// Where views show, last frame.
    view_rect: Rect,
    /// Where the last view drawn showed, whether it was the active view or not.
    pane: Rect,
    /// What the Project Browser keeps to, and its search.
    browser_tab: browser::Tab,
    browser_find: String,
    /// The family just loaded, highlighted in the browser, and whether it still has to be scrolled to.
    browser_reveal: Option<String>,
    browser_scroll: bool,
    /// Unsaved changes were dealt with: the window may close.
    closing: bool,
    title: String,
    styled: bool,
    /// The updater, which the desktop app attaches: a window starts without one, and so never phones home.
    pub updates: Option<bimcraft_update::Updater>,
    /// The Assistant palette's: the user's provider, model and key, and the chat, which the desktop app gives a network (`assistant::State::attach`): a window starts without one.
    pub assistant: assistant::State,
    /// The 3D mouse's reader, which the desktop app attaches: a window starts without one, so a test never opens a device.
    pub space_mouse: Option<spacemouse::SpaceMouse>,
    /// The reader of Revit files, which the desktop app attaches (`bimcraft-rvt` is Apache-2.0 only, so this crate never depends on
    /// it): a window starts without one, so it offers no `.rvt` and a test never reads a real one.
    pub revit: Option<revit::Importer>,
    /// The control port, when the window was started with one or Settings opened it: agents work on this project through it.
    control: Option<control::Control>,
    /// File > Settings > Agents: whether the window opens the port, on which, and whether agents may edit or only read.
    agents: control::Agents,
    /// Co-Work: the session the window is in, what Settings keeps of it, and its dialog while open.
    cowork: Option<cowork::Live>,
    pub(crate) cowork_prefs: cowork::Prefs,
    cowork_dialog: Option<cowork::Dialog>,
    /// What the window keeps of the others in the session and of where it is itself.
    cowork_seen: cowork::Seen,
    /// The session's shared AI chat, as this window takes part in it.
    cowork_ai: cowork::Ai,
    /// A host with guests in that was asked to close: asking whether to end the session (false), or told to (true).
    cowork_quit: Option<bool>,
    /// The user's Python scripts: the folder, the Player's forms, the run going on.
    pub(crate) pyaddins: pyaddins::PyAddins,
    /// The Revit file being read, on a thread of its own.
    revit_job: Option<revit::Job>,
    /// A big project being read on a thread of its own (`opening.rs`).
    opening: Option<opening::Opening>,
    /// Whether the machine has started to swap, and the banner that says so (`swap.rs`).
    swapping: swap::Swapping,
    /// Files to open at the next frame: the command line's, and what the system asked for while a Revit file was being read.
    opens: Vec<PathBuf>,
    /// The file dialog that is open, if one is: it is on a thread of its own, and answers in a later frame.
    dialog: Option<dialog::Dialog>,
    /// The asks made while this frame was drawn, begun at its end where the window to parent them to is known.
    dialog_requests: Vec<dialog::Request>,
    /// Whether the window is being drawn: an ask then waits for the frame's end to be parented; outside one it begins at once.
    in_frame: bool,
    /// What the last Revit import left out and brought in, for as long as its project is the one open.
    revit_report: Option<revit::Report>,
    /// File > Export…, while it is open.
    export_dialog: Option<export::Dialog>,
    /// Print Sets, while it is open.
    print_sets: Option<printsets::Dialog>,
    /// The Publisher, while it is open.
    publisher: Option<publisher::Dialog>,
    /// The name asked for a print set of the views picked in the Project Browser.
    name_set: Option<printsets::NameSet>,
    /// The views and sheets picked in the Project Browser (Ctrl and Shift pick more than one), and the one a Shift-click runs from.
    browser_picked: Vec<browser::Pick>,
    /// Every row picked in the Project Browser, in the order picked: views, links, types and families too.
    browser_sel: Vec<browser::BrowserSel>,
    browser_anchor: Option<browser::BrowserSel>,
    /// Whether the last click was in the Project Browser, which takes Delete for the rows it picks.
    browser_focus: bool,
    /// Where the Project Browser's palette was drawn, last frame, to tell its clicks from the window's.
    browser_rect: Rect,
    /// Expand All or Collapse All, for the next frame's groups.
    browser_fold: Option<bool>,
    /// The export being written, on a thread of its own.
    export_job: Option<export::worker::Running>,
    /// The format the last export was to, and each format's settings, for the next export while the window is open.
    export_format: Option<String>,
    export_last: std::collections::BTreeMap<String, bimcraft_core::export::Options>,
    /// What prints: the system's spooler, or in a test one that only remembers.
    spooler: std::sync::Arc<dyn export::print::Spooler>,
}

/// The Options Bar's Height: up to a level above the plan's `level` (by default the next one up),
/// or Unconnected, with a field for the height. `top` and `height` are the tool's own.
fn height_options(ui: &mut Ui, m: &Model, level: Id, top: &mut Option<Option<Id>>, height: &mut String, salt: &str) {
    let z = m.elevation(level);
    let above: Vec<(Id, &str)> = m.levels().into_iter().filter(|(_, l)| l.elevation > z).map(|(id, l)| (id, l.name.as_str())).collect();
    let now = top.unwrap_or_else(|| above.first().map(|(id, _)| *id));
    let current = now.and_then(|id| m.level(id)).map_or(t("Unconnected"), |l| l.name.as_str());
    let label = ui.label(t("Height:"));
    let combo = ComboBox::from_id_salt(salt).selected_text(current).width(130.0).show_ui(ui, |ui| {
        for (id, name) in &above {
            if ui.selectable_label(now == Some(*id), *name).clicked() {
                *top = Some(Some(*id));
            }
        }
        if ui.selectable_label(now.is_none(), t("Unconnected")).clicked() {
            *top = Some(None);
        }
    });
    combo.response.labelled_by(label.id);
    if now.is_none() {
        ui.add(TextEdit::singleline(height).desired_width(64.0).hint_text(m.units.name())).labelled_by(label.id);
    }
}

/// How a slope is typed and shown: percent (rise over run), degrees, or a grade (1 : the run for a rise of one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlopeUnit {
    Percent,
    Degrees,
    Grade,
}

impl SlopeUnit {
    pub(crate) const ALL: [SlopeUnit; 3] = [SlopeUnit::Percent, SlopeUnit::Degrees, SlopeUnit::Grade];

    pub(crate) fn label(self) -> &'static str {
        match self {
            SlopeUnit::Percent => msg!("Percent (%)"),
            SlopeUnit::Degrees => msg!("Degrees (°)"),
            SlopeUnit::Grade => msg!("Grade (1:x)"),
        }
    }

    /// A slope of `percent`, as this unit writes it.
    pub(crate) fn show(self, percent: f64) -> String {
        let trim = |x: f64, places: usize| {
            let s = format!("{x:.places$}");
            if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
        };
        match self {
            SlopeUnit::Percent => trim(percent, 2),
            SlopeUnit::Degrees => trim(bimcraft_core::ramps::degrees(percent), 2),
            SlopeUnit::Grade => format!("1:{}", trim(bimcraft_core::ramps::grade(percent), 2)),
        }
    }

    /// What is typed in this unit, as percent: a grade as `1:12`, `1/12` or `12`.
    pub(crate) fn read(self, typed: &str) -> Option<f64> {
        let s = typed.trim().trim_end_matches(['%', '°']).trim();
        let p = match self {
            SlopeUnit::Percent => crate::properties::number(s)?,
            SlopeUnit::Degrees => crate::properties::number(s).filter(|d| *d > 0.0 && *d < 89.0)?.to_radians().tan() * 100.0,
            SlopeUnit::Grade => {
                let run = match s.split_once([':', '/']) {
                    Some((rise, run)) => crate::properties::number(run)? / crate::properties::number(rise).filter(|r| *r > 0.0)?,
                    None => crate::properties::number(s)?,
                };
                if run > 0.0 { 100.0 / run } else { return None }
            }
        };
        (p.is_finite() && p > 0.0).then_some(p)
    }
}

/// How the Ramp tool draws a ramp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RampShape {
    /// Along a line, the stretch to the next click straight.
    Straight,
    /// Along a line, the stretch to the next click an arc leaving the one before smoothly.
    Arc,
    /// Round a centre, as far as it needs to reach its top.
    Circular,
}

/// How the Stair tool draws a stair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StairShape {
    /// Along a line, the stretch to the next click straight.
    Straight,
    /// Along a line, the stretch to the next click an arc leaving the one before smoothly.
    Arc,
    /// About a centre.
    Spiral,
    /// Riser by riser.
    Risers,
}

/// The params for the top an Options Bar set from the plan of `level`: up to a level, or
/// unconnected at a height.
fn top_params(m: &Model, level: Id, top: Option<Option<Id>>, height: &str) -> Result<Value, String> {
    match top.unwrap_or_else(|| m.level_above(level).and_then(|g| m.elements.id(g))) {
        Some(t) => Ok(json!({"top_level": t})),
        None => m.units.parse(height).map(|h| json!({"height": h})).ok_or_else(|| tf("`{}` is not a height", &[height])),
    }
}

/// A ribbon button: an icon over its label, tinted while its tool is on; as wide as its label, which breaks over two lines
/// when one would make it wider than `WIDE`.
fn big_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str) -> Response {
    let tip = crate::shortcuts::tip_with_shortcuts(label, tip);
    ribbon_button(ui, icon, label, active, &tip, true, None)
}

/// A big ribbon button, or its row in a list, whose icon and name are in `own` rather than the theme's ink: Finish Edit Mode's
/// green and Cancel Edit Mode's red.
fn inked_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str, own: Option<Color32>) -> Response {
    let tip = crate::shortcuts::tip_with_shortcuts(label, tip);
    ribbon_button(ui, icon, label, active, &tip, true, own)
}

/// A ribbon button whose label is a plugin's data: it isn't translated, as its manifest wrote it, and it has no icon
/// (icons come later, from a limited set of glyphs in the manifest).
fn plugin_button(ui: &mut Ui, label: &str, tip: &str) -> Response {
    const WIDE: f32 = 78.0;
    if ribbon::left_out(label) {
        return ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
    }
    if ribbon::listing() {
        return plugin_row(ui, label, tip);
    }
    if let Some(r) = ribbon::handed_over(ui) {
        return r;
    }
    let (label, tip) = (label.to_string(), t(tip));
    let font = FontId::proportional(12.0);
    let wide = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), pal().text).size().x;
    let one = wide(&label);
    let lines: Vec<String> = match label.char_indices().filter(|(_, c)| *c == ' ').min_by_key(|(i, _)| i.abs_diff(label.len() / 2)) {
        Some((at, _)) if one + 12.0 > WIDE => vec![label[..at].to_string(), label[at + 1..].to_string()],
        _ => vec![label.clone()],
    };
    let width = lines.iter().map(|l| wide(l)).fold(0.0, f32::max) + 12.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width.max(54.0), 60.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, false, &label));
    let (fill, stroke, ink) = match r.hovered() && enabled {
        true => (pal().hover_fill, Stroke::new(1.0, pal().hover), pal().text),
        false => (Color32::TRANSPARENT, Stroke::NONE, if enabled { pal().text } else { pal().muted.gamma_multiply(0.6) }),
    };
    let stroke = if r.has_focus() { style::focus_ring() } else { stroke };
    ui.painter().rect(rect, 6.0, fill, stroke, StrokeKind::Inside);
    let top = rect.center_top() + vec2(0.0, 30.0 - 6.5 * (lines.len().saturating_sub(1)) as f32);
    for (i, line) in lines.iter().enumerate() {
        ui.painter().text(top + vec2(0.0, 13.0 * i as f32), Align2::CENTER_CENTER, line, font.clone(), ink);
    }
    r.on_hover_text(tip)
}

/// A plugin's button in its panel's list: its row is text alone, as its ribbon button has no icon.
fn plugin_row(ui: &mut Ui, label: &str, tip: &str) -> Response {
    let width = if ribbon::in_palette() { ui.available_width() } else { ui.available_width().max(200.0) };
    let (rect, r) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, false, label));
    let (fill, ink) = match r.hovered() && enabled {
        true => (pal().hover_fill, pal().text),
        false => (Color32::TRANSPARENT, if enabled { pal().text } else { pal().muted.gamma_multiply(0.6) }),
    };
    let stroke = if r.has_focus() { style::focus_ring() } else { Stroke::NONE };
    let p = ui.painter();
    p.rect(rect, 4.0, fill, stroke, StrokeKind::Inside);
    p.text(rect.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(12.5), ink);
    r.on_hover_text(t(tip))
}

fn ribbon_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str, translate: bool, own: Option<Color32>) -> Response {
    const WIDE: f32 = 78.0;
    if ribbon::left_out(label) {
        return ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
    }
    let name = label;
    if ribbon::listing() {
        return list_row_in(ui, icon, label, active, tip, translate, own);
    }
    if let Some(r) = ribbon::handed_over(ui) {
        return r;
    }
    let (label, tip) = if translate { (t(label).to_string(), t(tip)) } else { (label.to_string(), t(tip)) };
    let font = FontId::proportional(12.0);
    let wide = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), pal().text).size().x;
    let one = wide(&label);
    // The space nearest the middle, for a label too wide for one line.
    let lines: Vec<String> = match label.char_indices().filter(|(_, c)| *c == ' ').min_by_key(|(i, _)| i.abs_diff(label.len() / 2)) {
        Some((at, _)) if one + 12.0 > WIDE => vec![label[..at].to_string(), label[at + 1..].to_string()],
        _ => vec![label.to_string()],
    };
    let width = lines.iter().map(|l| wide(l)).fold(0.0, f32::max) + 12.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width.max(54.0), 60.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, active, &label));
    let (fill, stroke, mut ink) = match (active, r.hovered() && enabled) {
        (true, _) => (pal().select_fill, Stroke::new(1.0, pal().accent), pal().accent_ink),
        (false, true) => (pal().hover_fill, Stroke::new(1.0, pal().hover), pal().icon),
        (false, false) => (Color32::TRANSPARENT, Stroke::NONE, if enabled { pal().icon } else { pal().icon.gamma_multiply(0.35) }),
    };
    if let Some(own) = own.filter(|_| enabled) {
        ink = own;
    }
    // Keyboard focus shows as a ring, whatever else the button shows.
    let stroke = if r.has_focus() { style::focus_ring() } else { stroke };
    let p = ui.painter();
    p.rect(rect, 6.0, fill, stroke, StrokeKind::Inside);
    icons::paint(p, icon, Rect::from_center_size(rect.center_top() + vec2(0.0, 18.0), vec2(26.0, 26.0)), ink);
    let text = match (active, enabled) {
        (true, _) => pal().accent_ink,
        (false, true) => pal().text,
        (false, false) => pal().muted.gamma_multiply(0.6),
    };
    let text = own.filter(|_| enabled).unwrap_or(text);
    for (i, line) in lines.iter().enumerate() {
        p.text(rect.center_top() + vec2(0.0, 40.0 + 13.0 * i as f32), Align2::CENTER_CENTER, line, font.clone(), text);
    }
    if ribbon::editing_tools() {
        return edit_tool(ui, r, rect, name);
    }
    r.on_hover_text(tip)
}

/// A small ribbon button: an icon alone, as in Revit's Modify panel; its name in its tooltip.
pub(crate) fn small_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str) -> Response {
    if ribbon::left_out(label) {
        return ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
    }
    let name = label;
    if ribbon::listing() {
        return list_row(ui, icon, label, active, tip);
    }
    if let Some(r) = ribbon::handed_over(ui) {
        return r;
    }
    let (label, tip) = (t(label), t(tip));
    let tip = crate::shortcuts::tip_with_shortcuts(name, tip);
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 25.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, active, label));
    let (fill, stroke, ink) = match (active, r.hovered() && enabled) {
        (true, _) => (pal().select_fill, Stroke::new(1.0, pal().accent), pal().accent_ink),
        (false, true) => (pal().hover_fill, Stroke::new(1.0, pal().hover), pal().icon),
        (false, false) => (Color32::TRANSPARENT, Stroke::NONE, if enabled { pal().icon } else { pal().icon.gamma_multiply(0.35) }),
    };
    let stroke = if r.has_focus() { style::focus_ring() } else { stroke };
    ui.painter().rect(rect, 6.0, fill, stroke, StrokeKind::Inside);
    icons::paint(ui.painter(), icon, Rect::from_center_size(rect.center(), vec2(19.0, 19.0)), ink);
    if ribbon::editing_tools() {
        return edit_tool(ui, r, rect, name);
    }
    r.on_hover_text(tip)
}

/// A ribbon button in its panel's list: a row of its icon and its name.
fn list_row(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str) -> Response {
    list_row_in(ui, icon, label, active, tip, true, None)
}

/// [`list_row`], its icon and name in `own` where it has an ink of its own ([`inked_button`]).
fn list_row_in(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str, translate: bool, own: Option<Color32>) -> Response {
    if ribbon::left_out(label) {
        return ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
    }
    let name = label;
    let (label, tip) = if translate { (t(label).to_string(), t(tip)) } else { (label.to_string(), t(tip)) };
    // A panel's list is at least a menu wide; the Tools palette's rows are as wide as its column.
    let width = if ribbon::in_palette() { ui.available_width() } else { ui.available_width().max(200.0) };
    let (rect, r) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, active, &label));
    let fill = match (active, r.hovered() && enabled) {
        (true, _) => pal().select_fill,
        (false, true) => pal().hover_fill,
        (false, false) => Color32::TRANSPARENT,
    };
    let p = ui.painter();
    p.rect_filled(rect, 6.0, fill);
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, style::focus_ring(), StrokeKind::Inside);
    }
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let ink = own.unwrap_or(if active { pal().accent_ink } else { pal().icon });
    icons::paint(p, icon, Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(20.0, 20.0)), dim(ink));
    let text = own.unwrap_or(if active { pal().accent_ink } else { pal().text });
    p.text(rect.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(13.0), dim(text));
    if ribbon::editing_tools() {
        return edit_tool(ui, r, rect, name);
    }
    r.on_hover_text(tip)
}

/// In Edit Tools a tool's button or row is a box to tick, what the ribbon or the Tools palette shows: a click ticks or clears it and
/// takes no tool. `name` is its English name, which the settings file keeps.
fn edit_tool(ui: &Ui, r: Response, rect: Rect, name: &str) -> Response {
    let shown = !ribbon::tool_hidden(name);
    let label = t(name);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, shown, label));
    let p = ui.painter();
    if !shown {
        p.rect_filled(rect, 6.0, pal().panel.gamma_multiply(0.7));
    }
    let tick = Rect::from_min_size(pos2(rect.right() - 15.0, rect.top() + 3.0), vec2(12.0, 12.0));
    p.rect(tick, 2.0, if shown { pal().accent } else { pal().surface }, Stroke::new(1.0, pal().accent_ink), StrokeKind::Inside);
    if shown {
        let ends = vec![tick.left_center() + vec2(2.5, 0.0), tick.center_bottom() - vec2(1.0, 3.0), tick.right_top() + vec2(-2.5, 3.0)];
        p.line(ends, Stroke::new(1.5, Color32::WHITE));
    }
    if r.clicked() {
        ribbon::toggle(name);
    }
    ui.interact(rect, r.id.with("edit-tool"), Sense::hover()).on_hover_text(label)
}

/// Buttons stacked three high in a panel, as Revit's Settings panel stacks them; in the panel's list they are rows like any other.
pub(crate) fn stacked(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        if !ribbon::listing() {
            ui.spacing_mut().item_spacing.y = 2.0;
        }
        add(ui);
    });
}

/// A button stacked three high in a panel (see [`stacked`]): its icon and its name in a row.
pub(crate) fn stacked_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, tip: &str) -> Response {
    if ribbon::left_out(label) {
        return ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
    }
    let name = label;
    if ribbon::listing() {
        return list_row(ui, icon, label, active, tip);
    }
    if let Some(r) = ribbon::handed_over(ui) {
        return r;
    }
    let (label, tip) = (t(label), t(tip));
    let font = FontId::proportional(12.0);
    let width = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text).size().x + 28.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width, 16.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, active, label));
    let fill = match (active, r.hovered() && enabled) {
        (true, _) => pal().select_fill,
        (false, true) => pal().hover_fill,
        (false, false) => Color32::TRANSPARENT,
    };
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let (ink, text) = if active { (pal().accent_ink, pal().accent_ink) } else { (pal().icon, pal().text) };
    ui.painter().rect_filled(rect, 3.0, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 3.0, style::focus_ring(), StrokeKind::Inside);
    }
    icons::paint(ui.painter(), icon, Rect::from_center_size(rect.left_center() + vec2(10.0, 0.0), vec2(14.0, 14.0)), dim(ink));
    ui.painter().text(rect.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, label, font, dim(text));
    if ribbon::editing_tools() {
        return edit_tool(ui, r, rect, name);
    }
    r.on_hover_text(tip)
}

/// A small icon button, named for screen readers and tests.
fn icon_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let label = t(label);
    let (rect, r) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let (ink, hover) = style::icon_inks();
    if r.hovered() {
        ui.painter().rect_filled(rect, 6.0, hover);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 6.0, style::focus_ring(), StrokeKind::Inside);
    }
    icons::paint(ui.painter(), icon, Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), ink);
    r.on_hover_text(label)
}

/// The app bar's AI button: lit while it is `on`, a checkbox to a screen reader, what a click turns on or off.
fn toggle_button(ui: &mut Ui, icon: Icon, label: &str, on: bool, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
    let (ink, hover) = style::icon_inks();
    if on {
        ui.painter().rect_filled(rect, 6.0, pal().accent);
    } else if r.hovered() {
        ui.painter().rect_filled(rect, 6.0, hover);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 6.0, style::focus_ring(), StrokeKind::Inside);
    }
    icons::paint(ui.painter(), icon, Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), if on { Color32::WHITE } else { ink });
    r.on_hover_text(tip)
}

/// An undo step as Undo's list names it: what it made (Create Walls) or took away (Delete Door), or else its command.
fn step_name(st: &engine::Step) -> String {
    named(&st.label, &st.made, &st.removed)
}

/// A step named by its label and what it made and took away: Create Walls, Delete Door, or its command.
fn named<C: AsRef<str>>(label: &str, made: &[(C, usize)], removed: &[(C, usize)]) -> String {
    let one = |list: &[(C, usize)]| match list {
        [(c, n)] => Some(lang::category(c.as_ref(), *n > 1)),
        _ => None,
    };
    if let Some(asked) = assistant::step_label(label) {
        return asked;
    }
    let named = match (made, removed) {
        (made, []) if !made.is_empty() => one(made).map(|c| tf("Create {}", &[&c])),
        ([], removed) if !removed.is_empty() => one(removed).map(|c| tf("Delete {}", &[&c])),
        _ => None,
    };
    named.unwrap_or_else(|| t(label).to_string())
}

/// A tab, of the ribbon or of a view. Contextual tabs are green, as Revit's are.
fn tab_button(ui: &mut Ui, label: &str, active: bool, contextual: bool) -> Response {
    tab_button_with(ui, label, active, contextual, Sense::click(), (0.0, 0.0))
}

/// A tab that senses what `sense` says (a view's drags too), `room` px wider on its right for what's drawn in it (a view's ×).
/// `room`: points kept clear left of the label (an icon's) and right of it (a close button's).
fn tab_button_with(ui: &mut Ui, label: &str, active: bool, contextual: bool, sense: Sense, (lead, room): (f32, f32)) -> Response {
    let label = t(label);
    let font = if active { style::semibold(13.0) } else { FontId::proportional(13.0) };
    let size = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text).size();
    let (rect, r) = ui.allocate_exact_size(vec2(size.x + 24.0 + lead + room, 24.0), sense);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, label));
    // A pill: the open tab in the accent's soft tint, a contextual one solid green when open and tinted green when not.
    let (fill, stroke, ink) = match (contextual, active, r.hovered()) {
        (true, true, _) => (pal().context, Stroke::NONE, pal().on_context),
        (true, false, _) => (pal().context_fill, Stroke::new(1.0, pal().context.gamma_multiply(0.5)), pal().context),
        (false, true, _) => (pal().select_fill, Stroke::NONE, pal().accent_ink),
        (false, false, true) => (pal().hover_fill, Stroke::NONE, pal().text),
        (false, false, false) => (Color32::TRANSPARENT, Stroke::NONE, pal().text),
    };
    let p = ui.painter();
    let radius = CornerRadius::same(6);
    p.rect(rect, radius, fill, stroke, StrokeKind::Inside);
    if r.has_focus() {
        p.rect_stroke(rect, radius, style::focus_ring(), StrokeKind::Inside);
    }
    p.text(rect.center() + vec2((lead - room) / 2.0, 0.0), Align2::CENTER_CENTER, label, font, ink);
    r
}

/// How tall a card floating over a view is (its tabs, its view control bar), points.
const FLOATING_CARD: f32 = 30.0;

/// The ribbon's tabs, in order, with the icon the Tools palette's rail gives each (the contextual tab comes after them).
const TABS: [(Tab, &str, Icon); 14] = [
    (Tab::Architecture, msg!("Architecture"), Icon::Wall),
    (Tab::Structure, msg!("Structure"), Icon::Beam),
    (Tab::Plumbing, msg!("Plumbing"), Icon::Pipe),
    (Tab::Electrical, msg!("Electrical"), Icon::Luminaire),
    (Tab::Lightning, msg!("Lightning Protection"), Icon::DownConductor),
    (Tab::Data, msg!("Data"), Icon::DataOutlet),
    (Tab::Insert, msg!("Insert"), Icon::ImportCad),
    (Tab::Annotate, msg!("Annotate"), Icon::Dimension),
    (Tab::Massing, msg!("Massing"), Icon::Mass),
    (Tab::Collaborate, msg!("Collaborate"), Icon::Cowork),
    (Tab::View, msg!("View"), Icon::View3D),
    (Tab::Manage, msg!("Manage"), Icon::Settings),
    (Tab::PyAddins, "PyAddins", Icon::Script),
    (Tab::Modify, "Modify", Icon::Modify),
];

/// The panels each built-in tab draws, for the preset editor: a panel's key is `tab:<tab>/<panel>` (`ТЗ-019`). `ribbon::panel`
/// keeps what it draws, and these make the list complete before a tab is opened. A panel a tool, a script or a plugin adds still
/// comes from the drawing; `Tab::Modify` lists the panels it always draws, the tool in hand adding the rest.
const PANELS: [(Tab, &[&str]); 14] = [
    (Tab::Architecture, &["Select", "Build", "Circulation", "Room & Area", "Opening", "Datum"]),
    (Tab::Structure, &["Select", "Structure", "Reinforcement", "Quantities", "Framing", "Foundation"]),
    (Tab::Plumbing, &["Select", "Plumbing & Piping"]),
    (Tab::Electrical, &["Select", "Electrical", "Symbols", "Conduit & Wire"]),
    (Tab::Lightning, &["Select", "Capture & Descent", "Earthing"]),
    (Tab::Data, &["Select", "Outlets & Equipment", "Cabling"]),
    (Tab::Insert, &["Link", "Import"]),
    (Tab::Annotate, &["Select", "Dimension", "Detail", "Region", "Text", "Measure", "Tag", "Symbols"]),
    (Tab::Massing, &["Conceptual Mass", "Model by Face"]),
    (Tab::Collaborate, &["Work Together"]),
    (Tab::View, &["Graphics", "Create", "Sheet Composition", "Windows"]),
    (Tab::Manage, &["Settings", "Inquiry", "Phasing", "Design Options", "Macros"]),
    (Tab::PyAddins, &["Scripts", "Run"]),
    (Tab::Modify, &["Select", "Properties", "Clipboard"]),
];

/// Adds one panel to its tab's group, keeping the order tabs and the panels in them are met, and every key once: what
/// `BimApp::panel_groups` builds the panels menu and the preset editor from.
fn add_panel(groups: &mut Vec<(String, Vec<String>)>, seen: &mut BTreeSet<String>, tab: &str, panel: &str) {
    let key = format!("tab:{tab}/{panel}");
    if !seen.insert(key) {
        return;
    }
    match groups.iter_mut().find(|(name, _)| name == tab) {
        Some((_, panels)) => panels.push(panel.to_string()),
        None => groups.push((tab.to_string(), vec![panel.to_string()])),
    }
}

/// A tab on the Tools palette's rail: its icon, lit while it is open; its name for screen readers and in its tooltip.
fn rail_button(ui: &mut Ui, icon: Icon, label: &str, open: bool) -> Response {
    let label = t(label);
    let (rect, r) = ui.allocate_exact_size(vec2(32.0, 30.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, open, label));
    let (fill, ink) = match (open, r.hovered()) {
        (true, _) => (pal().select_fill, pal().accent_ink),
        (false, true) => (pal().hover_fill, pal().icon),
        (false, false) => (Color32::TRANSPARENT, pal().icon),
    };
    let p = ui.painter();
    p.rect_filled(rect, 6.0, fill);
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, style::focus_ring(), StrokeKind::Inside);
    }
    icons::paint(p, icon, Rect::from_center_size(rect.center(), vec2(19.0, 19.0)), ink);
    r.on_hover_text(label)
}

/// The ribbon's name for the Wall tool drawing a curtain wall type.
const CURTAIN_TOOL: &str = msg!("Curtain Wall");

#[path = "app/actions.rs"]
mod app_actions;
#[path = "app/lifecycle.rs"]
mod app_lifecycle;
#[path = "app/ribbon_tabs.rs"]
mod app_ribbon_tabs;

impl BimApp {
    /// Cut a window's `events` for one frame after the first button press or release, and hold the
    /// rest, in order, for the frames after (true while any is held). egui takes where a click was,
    /// and what lay under it, from the pointer's last position in the frame, and counts two clicks in
    /// a frame as one: a hand that moves on between one frame and the next, as in fast drawing,
    /// would click somewhere else, or once.
    pub(crate) fn pace(&mut self, events: &mut Vec<Event>) -> bool {
        let mut all = std::mem::take(&mut self.held);
        all.append(events);
        if let Some(cut) = all.iter().position(|e| matches!(e, Event::PointerButton { .. })) {
            self.held = all.split_off(cut + 1);
        }
        *events = all;
        !self.held.is_empty()
    }
}

impl BimApp {
    /// The window draws on `adapter`, a software adapter (`pacing::software`): its frames are paced by their cost, and the status
    /// bar says so once.
    pub fn software_rendering(&mut self, adapter: &str) {
        self.software_adapter = Some(adapter.to_string());
        if let Some(pacer) = self.frames.as_mut() {
            pacer.software = true;
        }
        if !self.status.error {
            self.status = Status { text: t("No graphics card found: drawing in software, frame rate limited").to_string(), error: false };
        }
    }

    /// Where the window paces its own frames: the surface for its adapter, set once (`pacing::surface_for`), and the wait that keeps
    /// frames from coming closer than the monitor's refresh, the user's limit and, on a software adapter, the frames' cost. Only a
    /// frame's first pass waits: a sizing pass egui asks for comes at once.
    fn pace_frame(&mut self, ctx: &Context, host: &mut dyn Host) {
        let limit = self.frame_limit;
        let Some(pacer) = self.frames.as_mut() else { return };
        if ctx.current_pass_index() > 0 {
            return;
        }
        if !pacer.configured {
            let (software, monitor) = (pacer.software, pacer.monitor);
            host.configure_surface(&mut |backend, config| pacing::surface_for(backend, software, monitor, config));
            pacer.configured = true;
        }
        pacer.limit = limit;
        if !pacer.active() {
            return;
        }
        let now = std::time::Instant::now();
        let monitor = if pacer.monitor { pacer.every(now, || host.refresh_millihertz()) } else { std::time::Duration::ZERO };
        let every = pacer.every_for(now, monitor);
        let wait = pacer.wait(now, every);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
}

/// What draws the window and shows it, as the app's frames need it: eframe's on a graphics card (`eframe::Frame`), or the
/// processor's on a machine without one (`software`).
pub trait Host {
    /// The monitor's refresh rate, where it says.
    fn refresh_millihertz(&self) -> Option<u32>;
    /// What the frame before took the window, in seconds, the pacer's wait included.
    fn cpu_usage(&self) -> Option<f32>;
    /// Sets the wgpu surface once its adapter is known, by `choose` (backend and present configuration to configuration); a host
    /// without one does nothing.
    fn configure_surface(
        &mut self,
        choose: &mut dyn FnMut(eframe::wgpu::Backend, eframe::egui_wgpu::SurfaceConfig) -> eframe::egui_wgpu::SurfaceConfig,
    );
}

impl Host for eframe::Frame {
    fn refresh_millihertz(&self) -> Option<u32> {
        self.winit_window()?.current_monitor()?.refresh_rate_millihertz()
    }

    fn cpu_usage(&self) -> Option<f32> {
        self.info().cpu_usage
    }

    fn configure_surface(
        &mut self,
        choose: &mut dyn FnMut(eframe::wgpu::Backend, eframe::egui_wgpu::SurfaceConfig) -> eframe::egui_wgpu::SurfaceConfig,
    ) {
        if let Some(state) = self.wgpu_render_state() {
            let config = choose(state.adapter.get_info().backend, state.surface_config);
            if config != state.surface_config {
                self.set_wgpu_surface_config(config);
            }
        }
    }
}

impl BimApp {
    /// Runs before each pass, and while the window is hidden too: agents and a Co-Work session's guests are answered when the
    /// window is minimised.
    pub fn logic_on(&mut self, ctx: &Context, host: &mut dyn Host) {
        self.pace_frame(ctx, host);
        if let Some(mut bench) = self.bench.take() {
            // The host counts the frame before's wait as its processor time.
            let slept = self.frames.as_ref().map_or(0.0, |p| p.slept.0.as_secs_f32());
            bench.step(self, ctx, (host.cpu_usage().unwrap_or(0.0) - slept).max(0.0));
            self.bench = Some(bench);
        }
        self.pump(ctx);
    }

    /// Tab over the plan cycles through what's under the cursor, as in Revit (or moves between a shape's numbers),
    /// rather than moving the keyboard between widgets.
    pub fn input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if let Some(bench) = self.bench.as_mut() {
            bench.input(raw);
        }
        self.pace(&mut raw.events);
        raw.events.append(&mut self.forwarded);
        // Flying, the pointer is hidden (and on X11, which can't lock it, still roams the window): a click would act on
        // whatever it happens to be over.
        if self.orbit.fly.is_some() {
            raw.events.retain(|e| !matches!(e, Event::PointerButton { .. }));
        }
        // The family document's views take Tab themselves (F10c), the project's canvas being out of sight. Tab steps the
        // reading's fields; Shift+Tab steps the lines of the wall under the pointer, which a chain in hand would
        // otherwise never reach, `Tab` being the fields' from its first point on. Where no chain is drawn, it is Tab.
        if self.canvas.hovering() && self.active_family().is_none() && !ctx.egui_wants_keyboard_input() {
            for event in &raw.events {
                if let Event::Key { key: Key::Tab, pressed: true, modifiers, .. } = event {
                    if modifiers.shift {
                        self.face_cycle = true;
                    } else {
                        self.tab_cycle = true;
                    }
                }
            }
            raw.events.retain(|e| !matches!(e, Event::Key { key: Key::Tab, .. }));
        }
    }
}

/// eframe's window: the app's frames on a graphics card, through wgpu.
impl eframe::App for BimApp {
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.logic_on(ctx, frame);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.show_with_parent(ui, Some(frame));
    }

    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        self.input_hook(ctx, raw);
    }
}
