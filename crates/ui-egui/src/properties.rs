//! The Properties palette, laid out as Revit's: the Type Selector, the filter with Edit Type,
//! the parameters grouped under Constraints, Dimensions, Identity Data and Other, and Apply. It
//! shows the selected element, else what the tool places, else the view. Every edit is a
//! command (`modify`, or `type` from the Type Properties dialog), so it is checked, rolled back
//! when it breaks a rule, and undone like any other change.

use crate::popup::Modal;

use bimcraft_i18n::msg;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use bimcraft_core::dims::{self, Signs};
use bimcraft_core::element_json_with;
use bimcraft_core::family::{Kind as Holds, Under, Val};
use bimcraft_core::library::Kind as LibKind;
use bimcraft_core::model::{
    Element, Function, Guid, Id, Layer, Location, MAX_PAPER, MIN_PAPER, Model, PAPER_SIZES, ParameterKind, ProjectParameter, Scope,
    named_paper, paper as paper_mm,
};
use bimcraft_core::rooms::Rooms;
use bimcraft_core::schedule::{self, Field, Filter, Op, Sort};
use bimcraft_core::snap::Kind as Snap;
use bimcraft_core::units::{AreaUnit, Units, VolumeUnit};
use egui::{
    Align, Align2, Button, Checkbox, ComboBox, Context, FontId, Frame, Grid, Id as UiId, Key, Layout, Margin, Popup, Rect, RichText,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use serde_json::{Value, json};

pub(crate) struct RoofSlopeDialog {
    before: Arc<Model>,
    params: Value,
    all: bool,
}

use crate::icons::{self, Icon};
use crate::lang::{self, t, tf};
use crate::style::{GuideStyle, pal};
use crate::typeprops::{self, Head, Naming};
use crate::{BimApp, Sheet, Status, Tool};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    /// A number with no unit: an angle, a scale, a size on paper.
    Number,
    /// Degrees, or positive rise:run / rise/run, stored as degrees.
    RoofPitch,
    /// A length or an elevation, in the project's units.
    Length,
    /// `[x, y]`, lengths in the project's units, typed as `x, y`.
    Point,
    /// `[x, y]` on paper, in mm.
    PaperPoint,
    /// A mass's top outline: corners as `x, y`, parted by `;`, or blank for none.
    Outline,
    Flag,
    Level,
    /// A level, shown by name; read only.
    LevelName,
    /// A view, shown by name; read only.
    ViewName,
    /// A level, or none for a wall of unconnected height.
    TopLevel,
    /// A room's Upper Limit: a level, or Not Bounded (none), its Limit Offset then its height over its own level.
    UpperLimit,
    /// A wall's height: typed when its top is unconnected, else what its levels make it.
    Height,
    /// A length, or nothing, which its hint names when blank (a plan's top at the level above, a
    /// view with no far clip): typed, or cleared.
    Limit(&'static str),
    /// Whether a view is cropped: on crops it to what it shows (`crop`), off uncrops it.
    Crop,
    /// A plan's view range: Edit… opens the View Range dialog.
    Range,
    /// Derived from the rest; read only.
    Shown,
    /// A length (or several), read only.
    LengthShown,
    /// A length some elements have and others don't (an extrusion roof's start and end): typed, and
    /// no row without one.
    LengthIf,
    /// An area in m², read only: shown in m² or ft².
    AreaShown,
    /// A family's area in mm², read only: shown in m² or ft².
    Mm2Shown,
    /// A volume in m³, read only: shown in m³ or ft³.
    VolumeShown,
    /// A family's volume in mm³: shown in m³ or ft³.
    Mm3Shown,
    /// A mass in kg, read only: shown in kg or lb.
    Weight,
    /// A density in kg/m³, read only: shown in kg/m³ or lb/ft³.
    Ratio,
    /// An angle in degrees, typed as a number, shown with °.
    Angle,
    /// A slope, in degrees or percent as the project shows slopes.
    Slope,
    /// A length in m, read only.
    MetresShown,
    /// A dimension's values: lengths, or an angle's degrees.
    Values,
    /// A wall's location line: a drop-down.
    LocationLine,
    /// A detail line's line style: a drop-down of the project's.
    LineStyle,
    /// A filled region's boundary: a line style, or invisible lines (none).
    RegionLines,
    /// Which line of a run's section its heights are: a drop-down.
    Justification,
    /// Whether a roof or a floor is there (a wall's attachment), and a link that selects it; read only.
    Attached,
    /// An element it points at (a door's host wall): a link that selects it; read only.
    Link,
    /// One of these values (as the command names it, and its label): a drop-down, the first when it has none.
    Choice(&'static [(&'static str, &'static str)]),
    /// A wall's, a floor's or a roof's framing type: None or one of the project's, a drop-down, and beside it its Type Properties.
    Framing,
    /// A number, or nothing, which its hint names when blank (a floor's joists' direction, automatic): typed, or cleared.
    NumberOr(&'static str),
    /// A sheet's paper: a drop-down of named sizes, and Width and Height for a custom one.
    PaperSize,
    /// A sheet's orientation: landscape or portrait.
    PaperOrientation,
}

use Kind::*;

/// A parameter: its group, its field as `elements` names it (a field of a field after a dot, as
/// `view_range.cut`), its label, its editor.
type Row = (&'static str, &'static str, &'static str, Kind);

/// Field `key` of element `e`'s JSON, through the dots, shown as `kind`. The JSON leaves a number
/// out at 0 (a floor's offset), so a length or a number it hasn't got is 0; a `null` it has is
/// none (a section's far clip, which sees all there is).
fn field_of(e: &Value, key: &str, kind: Kind) -> Value {
    match key.split('.').try_fold(e, |v, k| v.get(k)) {
        Some(v) => v.clone(),
        None if matches!(kind, Length | Number | Angle | RoofPitch | Slope) => json!(0.0),
        None => Value::Null,
    }
}

/// Whether parameter `key` means anything for the one element `e` (as its JSON has it): a detail line's Center Mark Visible is
/// for an arc or a circle, its Revision for a cloud; on any other line they would only be switches that do nothing.
fn relevant(e: &Value, key: &str) -> bool {
    match (e["shape"].as_str(), key) {
        (Some(shape), "centre_mark") => matches!(shape, "arc" | "circle"),
        (Some(_), "revision") => !e["cloud"].is_null(),
        // A wall's Top Offset is from its top constraint: an unconnected wall stands `height` tall and has none.
        (_, "top_offset") => !e["top_level"].is_null(),
        // Opening Area is for a family that cuts its host, or a door's or a window's rectangle.
        (_, "values.Opening Area") => !e["values"]["Opening Area"].is_null(),
        // An extrusion roof takes its pitch from its profile, not the footprint's slope.
        (_, "slope") => e["extrusion"].is_null(),
        // A floor's joists run some way only once it's framed.
        (_, "framing_angle") => !e["framing"].is_null(),
        _ => true,
    }
}

/// `{key: val}` for `modify`, nested through the dots: modify merges into fields that are objects.
fn nested(key: &str, val: Value) -> Value {
    key.rsplit('.').fold(val, |v, k| json!({ k: v }))
}

/// The rows only a work plane-based family's components show, and the one only the others' do: as Revit's, both show their
/// height over their level as Elevation from Level.
const WORK_PLANE_ROWS: [&str; 3] = ["Schedule Level", "Work Plane", "Offset from Host"];
const LEVEL_ROWS: [&str; 1] = ["Level"];

/// Whether row `label` shows for components that are (`based`) or aren't of work plane-based families.
fn work_plane_row(label: &str, based: bool) -> bool {
    if based { !LEVEL_ROWS.contains(&label) } else { !WORK_PLANE_ROWS.contains(&label) }
}

fn rows(category: &str) -> &'static [Row] {
    match category {
        "wall" => &[
            (msg!("Constraints"), "location", msg!("Location Line"), LocationLine),
            ("Constraints", "level", msg!("Base Constraint"), Level),
            ("Constraints", "base_offset", msg!("Base Offset"), Length),
            ("Constraints", "attach_base", msg!("Base is Attached"), Attached),
            ("Constraints", "top_level", msg!("Top Constraint"), TopLevel),
            ("Constraints", "top_offset", msg!("Top Offset"), Length),
            ("Constraints", "height", msg!("Unconnected Height"), Height),
            ("Constraints", "attach_top", msg!("Top is Attached"), Attached),
            ("Constraints", "room_bounding", msg!("Room Bounding"), Flag),
            ("Constraints", "slant", msg!("Angle From Vertical"), Number),
            ("Dimensions", "length", "Length", LengthShown),
            ("Dimensions", "thickness", "Thickness", LengthShown),
            ("Dimensions", "area_m2", "Area", AreaShown),
            ("Dimensions", "openings_area_m2", msg!("Openings Area"), AreaShown),
            ("Dimensions", "radius", "Radius", LengthShown),
            (msg!("Other"), "start", msg!("Start"), Point),
            ("Other", "end", msg!("End"), Point),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
        ],
        "door" => &[
            ("Constraints", "level", "Level", LevelName),
            ("Dimensions", "width", "Width", LengthShown),
            ("Dimensions", "height", "Height", LengthShown),
            ("Dimensions", "values.Opening Area", msg!("Opening Area"), Mm2Shown),
            (msg!("Identity Data"), "mark", "Mark", Text),
            ("Other", "host", msg!("Host Wall"), Link),
            ("Other", "offset", "Offset", Length),
            ("Other", "flip_facing", msg!("Flip Facing"), Flag),
            ("Other", "flip_hand", msg!("Flip Hand"), Flag),
            ("Other", "slanted", msg!("Slanted with Wall"), Flag),
            ("Other", "code_check", msg!("Building Code"), Shown),
        ],
        "window" => &[
            ("Constraints", "level", "Level", LevelName),
            ("Constraints", "sill", "Sill Height", Length),
            ("Dimensions", "width", "Width", LengthShown),
            ("Dimensions", "height", "Height", LengthShown),
            ("Dimensions", "values.Opening Area", msg!("Opening Area"), Mm2Shown),
            ("Identity Data", "mark", "Mark", Text),
            ("Other", "host", "Host Wall", Link),
            ("Other", "offset", "Offset", Length),
            ("Other", "flip_facing", "Flip Facing", Flag),
            ("Other", "slanted", "Slanted with Wall", Flag),
        ],
        "room" => &[
            ("Constraints", "level", "Level", Level),
            ("Constraints", "top_level", msg!("Upper Limit"), UpperLimit),
            ("Constraints", "limit_offset", msg!("Limit Offset"), Length),
            ("Constraints", "base_offset", "Base Offset", Length),
            ("Dimensions", "area_m2", "Area", AreaShown),
            ("Dimensions", "perimeter_m", "Perimeter", MetresShown),
            ("Dimensions", "unbounded_height", msg!("Unbounded Height"), LengthShown),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
            ("Identity Data", "number", "Number", Text),
            ("Identity Data", "name", "Name", Text),
            ("Other", "point", msg!("Location"), Point),
            ("Other", "frozen", msg!("Frozen"), Flag),
            ("Other", "code_check", msg!("Building Code"), Shown),
        ],
        "floor" => &[
            ("Constraints", "level", "Level", Level),
            ("Constraints", "offset", msg!("Height Offset From Level"), Length),
            ("Dimensions", "slope", "Slope", Slope),
            ("Dimensions", "area_m2", "Area", AreaShown),
            ("Dimensions", "plan_area_m2", msg!("Plan Area"), AreaShown),
            ("Dimensions", "openings_area_m2", msg!("Openings Area"), AreaShown),
            ("Dimensions", "thickness", "Thickness", LengthShown),
            ("Structural", "structural", "Structural", Flag),
            ("Structural", "framing", "Framing", Framing),
            ("Structural", "framing_angle", msg!("Joist Direction"), NumberOr(msg!("Automatic"))),
            ("Graphics", "pattern_angle", "Pattern Angle", Angle),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
            ("Dimensions", "formwork_m2", msg!("Formwork Area"), AreaShown),
            ("Quantities", "rebar_kg", msg!("Rebar Weight"), Weight),
            ("Quantities", "rebar_ratio", msg!("Rebar Ratio"), Ratio),
        ],
        "ceiling" => &[
            ("Constraints", "level", "Level", Level),
            ("Constraints", "offset", "Height Offset From Level", Length),
            ("Dimensions", "area_m2", "Area", AreaShown),
            ("Dimensions", "openings_area_m2", msg!("Openings Area"), AreaShown),
            ("Dimensions", "thickness", "Thickness", LengthShown),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
        ],
        "shaft" => &[
            ("Constraints", "level", "Base Constraint", Level),
            ("Constraints", "base_offset", "Base Offset", Length),
            ("Constraints", "top_level", "Top Constraint", TopLevel),
            ("Constraints", "height", "Unconnected Height", Height),
            ("Dimensions", "area_m2", "Area", AreaShown),
        ],
        "mass" => &[
            ("Constraints", "level", "Base Constraint", Level),
            ("Constraints", "base_offset", "Base Offset", Length),
            ("Constraints", "top_level", "Top Constraint", TopLevel),
            ("Constraints", "height", "Unconnected Height", Height),
            ("Dimensions", "top", msg!("Top Outline"), Outline),
            ("Dimensions", "area_m2", "Area", AreaShown),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
            ("Dimensions", "gross_floor_area_m2", "Gross Floor Area", AreaShown),
            ("Identity Data", "name", "Name", Text),
        ],
        "level" => &[
            ("Constraints", "elevation", "Elevation", Length),
            ("Dimensions", "computation_height", msg!("Computation Height"), Length),
            ("Identity Data", "name", "Name", Text),
        ],
        "propertyline" => &[
            ("Constraints", "level", "Level", Level),
            ("Identity Data", "name", "Name", Text),
            ("Dimensions", "points", msg!("Boundary"), Outline),
            ("Dimensions", "area_m2", "Area", AreaShown),
        ],
        "grid" => &[("Identity Data", "name", "Name", Text), ("Other", "start", "Start", Point), ("Other", "end", "End", Point)],
        "dimension" => &[
            ("Dimensions", "values", "Value", Values),
            ("Text", "prefix", msg!("Prefix"), Text),
            ("Text", "suffix", msg!("Suffix"), Text),
            ("Text", "above", msg!("Above"), Text),
            ("Text", "below", msg!("Below"), Text),
            ("Text", "replace", msg!("Replace With Text"), Text),
            ("Other", "equality", msg!("Equality Display"), Flag),
            ("Other", "kind", "Kind", Shown),
            ("Other", "orient", msg!("Orientation"), Shown),
            ("Other", "at", msg!("Line Through"), Point),
        ],
        "text" => &[
            ("Text", "text", "Text", Text),
            ("Text", "override_format", msg!("Override Formatting"), Flag),
            ("Other", "angle", "Rotation", Angle),
            ("Other", "at", "Location", Point),
        ],
        "spot" => &[
            ("Dimensions", "elevation", "Elevation", LengthShown),
            ("Other", "host", msg!("Host"), Link),
            ("Other", "at", "Location", Point),
        ],
        "spotcoordinate" => &[
            ("Graphics", "leader", msg!("Leader"), Flag),
            ("Graphics", "shoulder", msg!("Has Shoulder"), Flag),
            ("Dimensions", "north", msg!("North / South"), LengthShown),
            ("Dimensions", "east", msg!("East / West"), LengthShown),
            ("Dimensions", "elevation", "Elevation", LengthShown),
            ("Other", "host", msg!("Host"), Link),
            ("Other", "at", "Location", Point),
        ],
        "line" => &[
            ("Graphics", "style", "Line Style", LineStyle),
            ("Dimensions", "length", "Length", LengthShown),
            ("Graphics", "centre_mark", msg!("Center Mark Visible"), Flag),
            ("Dimensions", "insulation", msg!("Insulation Width"), LengthIf),
            ("Dimensions", "cloud", msg!("Arc Length"), LengthIf),
            ("Identity Data", "revision", msg!("Revision"), Text),
            ("Other", "shape", "Shape", Shown),
        ],
        "region" => &[
            ("Graphics", "line_style", "Line Style", RegionLines),
            ("Graphics", "pattern_angle", "Pattern Angle", Angle),
            ("Dimensions", "area_m2", "Area", AreaShown),
        ],
        "detailgroup" => &[
            ("Identity Data", "type", "Group", Shown),
            ("Other", "angle", "Rotation", Angle),
            ("Other", "mirrored", msg!("Mirrored"), Flag),
            ("Other", "at", "Origin", Point),
            ("Other", "excluded", msg!("Excluded Members"), Shown),
        ],
        "modelgroup" => &[
            ("Constraints", "level", msg!("Reference Level"), Level),
            ("Constraints", "flexible", msg!("Flexible"), Flag),
            ("Identity Data", "type", "Group", Shown),
            ("Other", "angle", "Rotation", Angle),
            ("Other", "mirrored", msg!("Mirrored"), Flag),
            ("Other", "at", "Origin", Point),
            ("Other", "excluded", msg!("Excluded Members"), Shown),
        ],
        "repeatingdetail" => &[
            ("Identity Data", "type", "Group", Shown),
            ("Dimensions", "spacing", "Spacing", Length),
            ("Dimensions", "count", "Number", Shown),
            ("Other", "start", "Start", Point),
            ("Other", "end", "End", Point),
        ],
        "schedule" => &[("Identity Data", "name", "View Name", Text), ("Other", "of", "Category", Shown)],
        "view3d" => &[
            ("Identity Data", "name", "View Name", Text),
            (msg!("Camera"), "azimuth", "Azimuth", Angle),
            ("Camera", "elevation", "Elevation", Angle),
        ],
        "tag" => &[
            ("Graphics", "leader", msg!("Leader Line"), Flag),
            ("Other", "host", msg!("Tagged Element"), Link),
            ("Other", "offset", "Offset", Point),
        ],
        "sheet" => &[
            ("Identity Data", "number", msg!("Sheet Number"), Text),
            ("Identity Data", "name", msg!("Sheet Name"), Text),
            ("Other", "size", msg!("Size"), PaperSize),
            ("Other", "orientation", msg!("Orientation"), PaperOrientation),
        ],
        "viewport" => &[
            ("Identity Data", "title", "View Name", Shown),
            ("Graphics", "scale", msg!("View Scale (1 : n)"), Number),
            ("Graphics", "follow_scale", msg!("Follow View Scale"), Flag),
            ("Graphics", "angle", msg!("Rotation"), Angle),
            ("Other", "at", "Location", PaperPoint),
        ],
        // As Revit's: a work plane-based family's level is its Schedule Level, its height over it its Elevation from Level
        // (read only on a plane, which it follows), then what it is on and how far off it; another's, its Level and its
        // Elevation from Level (`work_plane_row`).
        "component" => &[
            ("Constraints", "level", "Level", Level),
            ("Constraints", "level", msg!("Schedule Level"), Level),
            ("Constraints", "offset", msg!("Elevation from Level"), Length),
            ("Constraints", "work_plane", "Work Plane", Shown),
            ("Constraints", "offset_from_host", msg!("Offset from Host"), Length),
            ("Dimensions", "values.Opening Area", msg!("Opening Area"), Mm2Shown),
            ("Other", "at", "Location", Point),
            ("Other", "angle", "Rotation", Angle),
        ],
        "column" | "structuralcolumn" => &[
            ("Constraints", "level", msg!("Base Level"), Level),
            ("Constraints", "base_offset", "Base Offset", Length),
            ("Constraints", "attach_base", "Base is Attached", Attached),
            ("Constraints", "top_level", msg!("Top Level"), TopLevel),
            ("Constraints", "top_offset", "Top Offset", Length),
            ("Constraints", "height", "Unconnected Height", Height),
            ("Constraints", "attach_top", "Top is Attached", Attached),
            ("Constraints", "room_bounding", msg!("Room Bounding"), Flag),
            ("Other", "at", "Location", Point),
            ("Other", "angle", "Rotation", Angle),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
            ("Dimensions", "formwork_m2", msg!("Formwork Area"), AreaShown),
            ("Quantities", "rebar_kg", msg!("Rebar Weight"), Weight),
            ("Quantities", "rebar_ratio", msg!("Rebar Ratio"), Ratio),
        ],
        // A bar's mark among its host's, the host's mark and its shape, worked out and not stored: read only.
        "rebar" => &[
            ("Identity Data", "mark", "Mark", Shown),
            ("Identity Data", "host_mark", "Host Mark", Shown),
            ("Dimensions", "length", "Length", LengthShown),
            ("Other", "shape_label", "Shape", Shown),
        ],
        "footing" => &[
            ("Constraints", "level", "Base Level", Level),
            ("Constraints", "base_offset", "Base Offset", Length),
            ("Constraints", "top_level", "Top Level", TopLevel),
            ("Constraints", "height", "Unconnected Height", Height),
            ("Other", "at", "Location", Point),
            ("Other", "angle", "Rotation", Angle),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
            ("Dimensions", "formwork_m2", msg!("Formwork Area"), AreaShown),
            ("Quantities", "rebar_kg", msg!("Rebar Weight"), Weight),
            ("Quantities", "rebar_ratio", msg!("Rebar Ratio"), Ratio),
        ],
        // A beam and a strip footing are runs with their quantities too, which a pipe has none of.
        "beam" | "stripfooting" => &[
            ("Constraints", "level", msg!("Reference Level"), Level),
            ("Constraints", "offset", msg!("Start Level Offset"), Length),
            ("Constraints", "end_offset", msg!("End Level Offset"), Limit(msg!("Same as start"))),
            ("Constraints", "justify", msg!("Z Justification"), Justification),
            ("Dimensions", "length", "Length", LengthShown),
            ("Identity Data", "system", "System", Text),
            ("Other", "start", "Start", Point),
            ("Other", "end", "End", Point),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
            ("Dimensions", "formwork_m2", msg!("Formwork Area"), AreaShown),
            ("Quantities", "rebar_kg", msg!("Rebar Weight"), Weight),
            ("Quantities", "rebar_ratio", msg!("Rebar Ratio"), Ratio),
        ],
        run if bimcraft_core::model::RUN_CATEGORIES.contains(&run) => &[
            ("Constraints", "level", msg!("Reference Level"), Level),
            ("Constraints", "offset", msg!("Start Level Offset"), Length),
            ("Constraints", "end_offset", msg!("End Level Offset"), Limit(msg!("Same as start"))),
            ("Constraints", "justify", msg!("Z Justification"), Justification),
            ("Dimensions", "length", "Length", LengthShown),
            ("Identity Data", "system", "System", Text),
            ("Other", "start", "Start", Point),
            ("Other", "end", "End", Point),
        ],
        "stair" => &[
            ("Constraints", "level", "Base Level", Level),
            ("Constraints", "top_level", "Top Level", TopLevel),
            ("Constraints", "height", "Unconnected Height", Height),
            ("Constraints", "base_offset", msg!("Base Offset"), Length),
            ("Constraints", "top_offset", msg!("Top Offset"), Length),
            (
                "Constraints",
                "line",
                msg!("Location Line"),
                Choice(&[("left", "Run: Left"), ("centre", "Run: Center"), ("right", "Run: Right")]),
            ),
            ("Constraints", "offset", msg!("Location Line Offset"), Length),
            ("Constraints", "multistorey", msg!("Multistorey"), Flag),
            ("Dimensions", "lock_going", msg!("Lock Tread Depth"), Flag),
            ("Dimensions", "width", msg!("Actual Run Width"), Length),
            ("Dimensions", "spiral.radius", msg!("Spiral Radius"), LengthIf),
            ("Dimensions", "riser", msg!("Maximum Riser Height"), Length),
            ("Dimensions", "tread", msg!("Actual Tread Depth"), Length),
            ("Dimensions", "risers", msg!("Actual Number of Risers"), Shown),
            ("Dimensions", "riser_height", msg!("Actual Riser Height"), LengthShown),
            ("Dimensions", "code_check", msg!("Building Code"), Shown),
            ("Other", "start", "Start", Point),
        ],
        "ramp" => &[
            ("Constraints", "level", "Base Level", Level),
            ("Constraints", "top_level", "Top Level", TopLevel),
            ("Constraints", "height", "Unconnected Height", Height),
            (
                "Constraints",
                "line",
                msg!("Location Line"),
                Choice(&[("left", "Run: Left"), ("centre", "Run: Center"), ("right", "Run: Right")]),
            ),
            ("Dimensions", "width", "Width", Length),
            ("Dimensions", "length", "Length", LengthShown),
            ("Dimensions", "code_check", msg!("Building Code"), Shown),
            ("Other", "start", "Start", Point),
        ],
        "railing" => &[
            ("Constraints", "level", "Level", Level),
            ("Constraints", "base_offset", "Base Offset", Length),
            ("Constraints", "host", "Host", Link),
            ("Constraints", "side", msg!("Side"), Shown),
            ("Constraints", "flip", msg!("Flipped"), Flag),
            ("Dimensions", "height", "Height", LengthShown),
        ],
        "roof" => &[
            ("Constraints", "level", "Base Level", Level),
            ("Constraints", "offset", "Base Offset", Length),
            ("Constraints", "extrusion.from", msg!("Extrusion Start"), LengthIf),
            ("Constraints", "extrusion.to", msg!("Extrusion End"), LengthIf),
            ("Structural", "framing", "Framing", Framing),
            ("Dimensions", "slope", "Slope", RoofPitch),
            ("Dimensions", "thickness", "Thickness", LengthShown),
            ("Dimensions", "ridge", msg!("Max Ridge Height"), LengthShown),
            ("Dimensions", "area_m2", "Area", AreaShown),
            ("Dimensions", "plan_area_m2", msg!("Plan Area"), AreaShown),
            ("Dimensions", "openings_area_m2", msg!("Openings Area"), AreaShown),
            ("Other", "gable", msg!("Gable Ends"), Flag),
            ("Dimensions", "volume_m3", "Volume", VolumeShown),
        ],
        "section" | "elevation" => &[
            ("Identity Data", "name", "View Name", Text),
            ("Identity Data", "number", "Number", Text),
            (msg!("Extents"), "crop", "Crop View", Crop),
            ("Extents", "near", msg!("Near Clip Offset"), Limit(msg!("Line"))),
            ("Extents", "depth", msg!("Far Clip Offset"), Limit(msg!("No Clip"))),
            ("Other", "start", "Start", Point),
            ("Other", "end", "End", Point),
        ],
        "detail" => &[
            ("Identity Data", "name", "View Name", Text),
            ("Identity Data", "number", "Number", Text),
            ("Identity Data", "parent", msg!("Parent View"), ViewName),
            ("Extents", "region", msg!("Region"), Shown),
        ],
        "pointcloud" => &[
            ("Constraints", "level", "Level", Level),
            ("Constraints", "offset", "Offset", Length),
            ("Identity Data", "cloud", msg!("Scan"), Shown),
            ("Identity Data", "source", "File", Shown),
            ("Identity Data", "points", "Points", Shown),
            ("Other", "at", msg!("Origin"), Point),
            ("Other", "angle", "Angle", Number),
        ],
        "cadimport" => &[
            ("Constraints", "level", "Level", Level),
            ("Identity Data", "cad", msg!("Drawing"), Shown),
            ("Identity Data", "source", "File", Shown),
            ("Identity Data", "linked", msg!("Linked File"), Shown),
            ("Identity Data", "unit", "Units", Shown),
            ("Identity Data", "entities", msg!("Entities"), Shown),
            ("Identity Data", "layers", "Layers", Shown),
            ("Other", "at", msg!("Position"), Point),
            ("Other", "angle", "Angle", Number),
            ("Other", "scale", "Scale", Number),
            ("Graphics", "colors", "Colors", Choice(&[("preserve", "Preserve"), ("invert", "Invert"), ("black", "Black and White")])),
        ],
        // A picture or a PDF's page placed in a plan: its file, its size (a PDF's paper and scale too), and whether it draws in
        // front of the model.
        "image" => &[
            ("Constraints", "level", "Level", Level),
            ("Identity Data", "source", "File", Shown),
            ("Identity Data", "linked", msg!("Linked File"), Shown),
            ("Identity Data", "page", msg!("Page"), Shown),
            ("Identity Data", "missing_fonts", msg!("Fonts Substituted"), Shown),
            ("Dimensions", "width", "Width", Length),
            ("Dimensions", "height", "Height", Length),
            ("Dimensions", "paper", msg!("Paper Size"), Shown),
            ("Dimensions", "scale", msg!("Scale (1 : n)"), Number),
            ("Graphics", "front", msg!("Draw in Front of Model"), Flag),
            ("Graphics", "snaps", msg!("Snap to Its Lines"), Flag),
            ("Other", "at", msg!("Position"), Point),
        ],
        "link" => &[
            ("Identity Data", "name", "Name", Text),
            ("Identity Data", "path", "File", Shown),
            ("Identity Data", "loaded", msg!("Loaded"), Shown),
            ("Other", "at", "Origin", Point),
            ("Other", "angle", "Angle", Number),
        ],
        _ => &[],
    }
}

/// A 3D view's rows when it has a camera: the azimuth and elevation mean nothing to a camera (it looks from its eye at its
/// target), so a viewport on a sheet shows just the view's name.
const VIEW3D_CAMERA: &[Row] = &[("Identity Data", "name", "View Name", Text)];

/// A floor plan's parameters, read from and written to its level.
const PLAN: &[Row] = &[
    ("Identity Data", "name", "View Name", Text),
    ("Extents", "id", msg!("Associated Level"), LevelName),
    ("Extents", "elevation", msg!("Level Elevation"), Length),
    ("Extents", "crop", "Crop View", Crop),
    ("Extents", "section_box", "Section Box", Flag),
    ("Extents", "view_range", msg!("View Range"), Range),
];

/// A plan view's parameters, read from and written to the plan view itself.
const PLAN_VIEW: &[Row] = &[
    ("Identity Data", "name", "View Name", Text),
    ("Extents", "level", "Associated Level", LevelName),
    ("Extents", "crop", "Crop View", Crop),
    ("Extents", "section_box", "Section Box", Flag),
    ("Extents", "view_range", "View Range", Range),
];

/// A dependent view's: its view range and graphics are its parent's, so it shows the parent, and a crop of its own.
const PLAN_DEPENDENT: &[Row] = &[
    ("Identity Data", "name", "View Name", Text),
    ("Extents", "level", "Associated Level", LevelName),
    ("Extents", "parent", msg!("Parent View"), ViewName),
    ("Extents", "crop", "Crop View", Crop),
];

/// Type `name` of `category` as the project's JSON holds it: `types` is the project's `Types` as JSON.
/// How wide and tall a wall type's sample is in the Type Selector's list.
const LAYERS: egui::Vec2 = vec2(40.0, 16.0);

/// Whether wall type `name` is a curtain wall's: a pattern of panels and mullions, not layers. Read from what the type
/// writes, a `curtain` pattern, so it needs nothing but that key.
fn curtain_type(model: &Model, name: &str) -> bool {
    model.types.wall.get(name).and_then(|t| serde_json::to_value(t).ok()).is_some_and(|v| is_curtain_json(&v))
}

/// Whether a wall type as JSON holds a curtain wall's pattern.
fn is_curtain_json(v: &Value) -> bool {
    !v.get("curtain").is_none_or(Value::is_null)
}

/// The Type Selector's list of wall types, `names` kept in their order: curtain walls under a heading of their own so they
/// don't mix with the rest, and only then a heading on the rest.
fn type_sections(names: &[String], curtain: impl Fn(&str) -> bool) -> Vec<(Option<&'static str>, Vec<String>)> {
    let (curtains, walls): (Vec<String>, Vec<String>) = names.iter().cloned().partition(|n| curtain(n));
    if curtains.is_empty() {
        return vec![(None, walls)];
    }
    vec![(Some(msg!("Walls")), walls), (Some(msg!("Curtain Walls")), curtains)]
}

/// What share of a wall type's thickness each of its layers takes, in its material's colour, from one face to the other. One
/// band, its colour unknown, for a type with no layers or thickness.
pub(crate) fn layer_bands(model: &Model, name: &str) -> Vec<(f32, Option<[u8; 3]>)> {
    let layers = model.types.wall.get(name).map_or(&[][..], |t| t.layers.as_slice());
    let total: f64 = layers.iter().map(|l| l.thickness).sum();
    if layers.is_empty() || total.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return vec![(1.0, None)];
    }
    layers.iter().map(|l| ((l.thickness / total) as f32, model.materials.get(&l.material).map(|m| m.color))).collect()
}

/// Wall type `name` as its section shows it, in `rect`: its layers side by side; a curtain wall's panels between mullions.
fn wall_type_sample(ui: &Ui, rect: Rect, model: &Model, name: &str) {
    let p = ui.painter();
    let line = Stroke::new(1.0, pal().muted);
    if curtain_type(model, name) {
        p.rect_filled(rect, 0.0, pal().select_fill);
        for f in [1.0 / 3.0, 2.0 / 3.0] {
            let x = rect.left() + rect.width() * f;
            p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], line);
        }
    } else {
        let mut x = rect.left();
        for (share, colour) in layer_bands(model, name) {
            let wide = share * rect.width();
            let fill = colour.map_or(pal().control, |[r, g, b]| egui::Color32::from_rgb(r, g, b));
            let band = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(wide, rect.height()));
            p.rect_filled(band, 0.0, fill);
            if x > rect.left() {
                p.line_segment([band.left_top(), band.left_bottom()], line);
            }
            x += wide;
        }
    }
    p.rect_stroke(rect, 0.0, line, StrokeKind::Inside);
}

fn type_json<'a>(types: &'a Value, category: &str, name: &str) -> &'a Value {
    let of = match category {
        "structuralcolumn" => &types["structural_column"],
        "curtainpanel" => &types["curtain_panel"],
        "cornermullion" => &types["corner_mullion"],
        run if bimcraft_core::model::RUN_CATEGORIES.contains(&run) => &types["runs"][category],
        other => &types[other],
    };
    &of[name]
}

/// A ramp's slope three ways, each with its label.
const SLOPES: [(crate::SlopeUnit, &str); 3] = [
    (crate::SlopeUnit::Percent, msg!("Slope (%)")),
    (crate::SlopeUnit::Degrees, msg!("Slope (°)")),
    (crate::SlopeUnit::Grade, msg!("Grade (1:x)")),
];

/// A type's parameters, as its Type Properties list them: the group it's under, its field, its label.
fn type_rows(category: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    const C: &str = msg!("Construction");
    const D: &str = msg!("Dimensions");
    const F: &str = msg!("Finishes");
    match category {
        "wall" => &[(C, "thickness", msg!("Width"))],
        "floor" => &[(C, "thickness", msg!("Default Thickness"))],
        "door" => &[(D, "width", msg!("Width")), (D, "height", msg!("Height"))],
        "window" => &[(D, "width", msg!("Width")), (D, "height", msg!("Height")), (C, "sill", msg!("Default Sill Height"))],
        "column" | "structuralcolumn" | "footing" => &[(D, "width", msg!("Width")), (D, "depth", msg!("Depth"))],
        run if bimcraft_core::model::RUN_CATEGORIES.contains(&run) => &[(D, "width", msg!("Width")), (D, "depth", msg!("Depth"))],
        "roof" => &[(C, "thickness", msg!("Thickness"))],
        "ceiling" => &[(C, "thickness", msg!("Thickness")), (C, "grid", msg!("Tile Size"))],
        "railing" => &[(C, "height", msg!("Height")), (C, "spacing", msg!("Baluster Spacing"))],
        "ramp" => &[(C, "thickness", msg!("Thickness"))],
        "stair" => &[
            (C, "waist", msg!("Monolithic Slab Thickness")),
            (C, "tread_thickness", msg!("Tread Thickness")),
            (C, "riser_thickness", msg!("Riser Thickness")),
            (C, "nosing", msg!("Nosing Length")),
            (C, "stringer_width", msg!("Stringer Width")),
            (C, "stringer_depth", msg!("Stringer Depth")),
            (C, "carriage_width", msg!("Middle Stringer Width")),
            (C, "carriage_depth", msg!("Middle Stringer Depth")),
            (C, "post", msg!("Spiral Post Diameter")),
            (F, "tread_cover", msg!("Tread Cover Thickness")),
            (F, "riser_cover", msg!("Riser Cover Thickness")),
            (F, "cover_nosing", msg!("Cover Nosing")),
            (F, "cover_side", msg!("Cover Side Overhang")),
        ],
        "curtainpanel" => &[(D, "thickness", msg!("Thickness")), (D, "offset", msg!("Offset"))],
        "mullion" => &[
            (D, "width", msg!("Width")),
            (D, "depth", msg!("Depth")),
            (D, "offset_x", msg!("X Offset")),
            (D, "offset_y", msg!("Y Offset")),
        ],
        "cornermullion" => &[
            (D, "width", msg!("Width")),
            (D, "depth", msg!("Depth")),
            (D, "offset_x", msg!("X Offset")),
            (D, "offset_y", msg!("Y Offset")),
            (D, "rotation", msg!("Rotation")),
        ],
        _ => &[],
    }
}

fn icon(category: &str) -> Icon {
    match category {
        "wall" => Icon::Wall,
        "door" => Icon::Door,
        "window" => Icon::Window,
        "room" => Icon::Room,
        "level" => Icon::Level,
        "grid" => Icon::Grid,
        "dimension" => Icon::Dimension,
        "section" => Icon::Section,
        "sheet" => Icon::Sheet,
        "viewport" => Icon::PlaceView,
        "elevation" => Icon::Elevation,
        "tag" => Icon::Tag,
        "schedule" => Icon::Schedule,
        "3d view" => Icon::View3D,
        "column" | "structuralcolumn" => Icon::Column,
        "beam" => Icon::Beam,
        "footing" => Icon::Footing,
        "stripfooting" => Icon::WallFooting,
        "pipe" => Icon::Pipe,
        "duct" => Icon::CableTray,
        "conduit" => Icon::Conduit,
        "cabletray" => Icon::CableTray,
        "wire" | "circuit" => Icon::Wire,
        "downconductor" => Icon::DownConductor,
        "groundconductor" => Icon::GroundConductor,
        "cable" => Icon::Cabling,
        "component" => Icon::Component,
        "stair" => Icon::Stair,
        "roof" => Icon::Roof,
        "floor" => Icon::Floor,
        "ceiling" | "ceiling plan" => Icon::Ceiling,
        "shaft" => Icon::Shaft,
        "mass" => Icon::Mass,
        "ramp" => Icon::Ramp,
        "railing" => Icon::Railing,
        "text" => Icon::Text,
        "line" => Icon::Line,
        "region" => Icon::FilledRegion,
        "spot" => Icon::Spot,
        "spotcoordinate" => Icon::SpotCoordinate,
        "northarrow" => Icon::NorthArrow,
        "view3d" => Icon::View3D,
        "pointcloud" => Icon::PointCloud,
        "cadimport" => Icon::ImportCad,
        "image" => Icon::Component,
        _ => Icon::Plan,
    }
}

/// A value as the palette and schedules show it: numbers to the hundredth.
pub(crate) fn text(v: &Value) -> String {
    match v {
        Value::Number(n) => n.as_f64().map_or_else(String::new, |x| format!("{}", (x * 100.0).round() / 100.0 + 0.0)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join(", "),
        Value::Bool(b) => (if *b { "Yes" } else { "No" }).into(),
        Value::Null => String::new(),
        Value::Object(_) => v.to_string(),
    }
}

pub(crate) fn number(s: &str) -> Option<f64> {
    let t = s.trim();
    let t = t.strip_prefix('±').unwrap_or(t);
    t.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// Roof instances and footprint edges store degrees. Zero is an edge's inherit sentinel, so
/// ratios and percentages must stay positive even at floating-point limits. Plain zero still means flat/inherit.
pub(crate) fn roof_pitch(input: &str) -> Option<f64> {
    let degrees = if let Some(percent) = input.trim().strip_suffix('%') {
        let percent = number(percent).filter(|n| *n > 0.0)?;
        Some(percent.atan2(100.0).to_degrees()).filter(|n| *n > 0.0)?
    } else if let Some((rise, run)) = input.split_once([':', '/']) {
        let rise = number(rise).filter(|n| *n > 0.0)?;
        let run = number(run).filter(|n| *n > 0.0)?;
        Some(rise.atan2(run).to_degrees()).filter(|n| *n > 0.0)?
    } else {
        number(input.trim().trim_end_matches('°').trim())?
    };
    (0.0..=bimcraft_core::model::MAX_SLOPE).contains(&degrees).then_some(degrees)
}

/// Match angle fields' degree suffix without rounding a stored pitch on its way back to an edit.
pub(crate) fn roof_pitch_text(pitch: f64) -> String {
    format!("{pitch}°")
}

/// How the palette writes a value: the project's units and decimals, the user's unit switch, and the project's signs.
#[derive(Clone)]
pub(crate) struct Format {
    pub units: Units,
    pub display: bimcraft_core::units::DisplayUnits,
    pub decimals: Option<u8>,
    pub show_units: bool,
    pub rounding: Option<u8>,
}

impl Format {
    pub(crate) fn of(m: &Model, show_units: bool) -> Format {
        Format { units: m.units, display: m.display.clone(), decimals: m.decimals, show_units, rounding: m.rounding }
    }

    /// A length rounded as the project rounds, before the point.
    fn rounded(&self, mm: f64) -> f64 {
        self.rounding.map_or(mm, |digits| self.units.round_before(mm, digits))
    }

    /// The format options of `quantity`.
    fn options(&self, quantity: bimcraft_core::units::Quantity) -> &bimcraft_core::units::FormatOptions {
        self.display.options(quantity)
    }

    /// Whether `quantity` writes its unit: its own setting, else the user's.
    fn shows_units(&self, quantity: bimcraft_core::units::Quantity) -> bool {
        self.options(quantity).show_units.unwrap_or(self.show_units)
    }

    /// The signs `quantity` writes: its own, or none.
    fn signs_for(&self, quantity: bimcraft_core::units::Quantity) -> Option<Signs> {
        let o = self.options(quantity);
        if o.positive.is_none() && o.zero.is_none() {
            return None;
        }
        Some(Signs {
            positive: o.positive.unwrap_or(dims::PositiveSign::Never),
            zero: o.zero.unwrap_or(dims::ZeroSign::Plain),
            suffix: o.suffix,
            text: o.text.clone(),
        })
    }

    /// The places after the point `quantity` shows.
    fn places(&self, quantity: bimcraft_core::units::Quantity) -> usize {
        usize::from(self.options(quantity).decimals.unwrap_or_else(|| quantity.default_decimals()))
    }

    /// `value` rounded as `quantity` rounds it.
    fn round_for(&self, quantity: bimcraft_core::units::Quantity, value: f64) -> f64 {
        self.options(quantity).round_value(value)
    }

    /// `number` and `unit` as `quantity` writes them: its sign, trailing zeros, grouping, symbol and spaces.
    fn render(&self, quantity: bimcraft_core::units::Quantity, number: String, zero: &str, unit: &str) -> String {
        let o = self.options(quantity);
        let number = o.without_trailing_zeros(number);
        let number = if o.suppress_zero_feet {
            let short = number.strip_prefix("0'-").or_else(|| number.strip_prefix("-0'-")).map(str::to_string);
            short.unwrap_or(number)
        } else {
            number
        };
        let number = self.display.decimal_style.apply(number, o.digit_grouping);
        let zero = self.display.decimal_style.apply(o.without_trailing_zeros(zero.to_string()), o.digit_grouping);
        let show = self.shows_units(quantity);
        let number = match self.signs_for(quantity) {
            Some(signs) => dims::signed_text(number, &zero, &signs),
            _ => number,
        };
        if show && !unit.is_empty() { o.with_unit(number, unit) } else { number }
    }
}

/// `text` with `unit` after it, when the user's setting shows units in values.
fn with_unit(text: String, unit: &str, show_units: bool) -> String {
    if show_units { format!("{text} {unit}") } else { text }
}

/// An area typed with any area unit, or none, as mm².
fn area_mm2(s: &str, units: Units) -> Option<f64> {
    let t = s.trim();
    let fallback = if units.imperial() { AreaUnit::SquareFeet } else { AreaUnit::SquareMetres };
    AreaUnit::ALL.into_iter().find_map(|u| {
        let v = t.strip_suffix(u.symbol()).or(if u == fallback { Some(t) } else { None })?;
        number(v).map(|x| x * u.mm2_per())
    })
}

/// An area typed in the project's units, as the m² it is in the model.
fn area_parsed(s: &str, units: Units) -> Result<Value, String> {
    area_mm2(s, units).map(|mm2| json!(mm2 / 1e6)).ok_or_else(|| tf("`{}` is not an area", &[s.trim()]))
}

/// An area typed in the project's units, as the mm² a family's value is.
fn area_mm2_parsed(s: &str, units: Units) -> Result<Value, String> {
    area_mm2(s, units).map(|mm2| json!(mm2)).ok_or_else(|| tf("`{}` is not an area", &[s.trim()]))
}

/// A volume typed with any volume unit, or none, as mm³.
fn volume_mm3(s: &str, units: Units) -> Option<f64> {
    let t = s.trim();
    let fallback = if units.imperial() { VolumeUnit::CubicFeet } else { VolumeUnit::CubicMetres };
    VolumeUnit::ALL.into_iter().find_map(|u| {
        let v = t.strip_suffix(u.symbol()).or(if u == fallback { Some(t) } else { None })?;
        number(v).map(|x| x * u.mm3_per())
    })
}

/// A volume typed in the project's units, as the m³ it is in the model.
fn volume_parsed(s: &str, units: Units) -> Result<Value, String> {
    volume_mm3(s, units).map(|mm3| json!(mm3 / 1e9)).ok_or_else(|| tf("`{}` is not a volume", &[s.trim()]))
}

/// A volume typed in the project's units, as the mm³ a family's value is.
fn volume_mm3_parsed(s: &str, units: Units) -> Result<Value, String> {
    volume_mm3(s, units).map(|mm3| json!(mm3)).ok_or_else(|| tf("`{}` is not a volume", &[s.trim()]))
}

/// An angle typed, in degrees: `30`, `30°`.
fn angle_parsed(s: &str) -> Result<Value, String> {
    number(s.trim().trim_end_matches('°').trim()).map(|x| json!(x)).ok_or_else(|| tf("`{}` is not an angle", &[s.trim()]))
}

/// A number as a family's value is stored, in mm, mm² or mm³: a plain string of it.
fn plain(x: f64) -> String {
    format!("{}", (x * 1e6).round() / 1e6 + 0.0)
}

/// Whether `text` already names a length's unit.
fn has_length_unit(text: &str) -> bool {
    text.ends_with("mm") || text.ends_with("cm") || text.ends_with('m') || text.contains('\'') || text.ends_with('"')
}

/// A family's value as Family Types shows it: a length in the project's units, an area in m² or ft², a volume in m³ or ft³.
pub(crate) fn family_shown(kind: Holds, raw: &str, units: Units, show_units: bool, display: &bimcraft_core::units::DisplayUnits) -> String {
    let Ok(x) = raw.trim().parse::<f64>() else {
        return raw.to_string();
    };
    let q = match kind {
        Holds::Length => bimcraft_core::units::Quantity::Length,
        Holds::Area => bimcraft_core::units::Quantity::Area,
        Holds::Volume => bimcraft_core::units::Quantity::Volume,
        Holds::Angle => bimcraft_core::units::Quantity::Angle,
        _ => return raw.to_string(),
    };
    let o = display.options(q);
    let show = o.show_units.unwrap_or(show_units);
    match kind {
        Holds::Length => {
            let text = o.without_trailing_zeros(units.field(x));
            // A length the units would round says its own (`55 mm` in metres): no second one.
            if show && !units.imperial() && !has_length_unit(&text) { o.with_unit(text, units.name()) } else { text }
        }
        Holds::Area => {
            let (area, unit) = display.area(units, x);
            let places = usize::from(o.decimals.unwrap_or_else(|| q.default_decimals()));
            let number = o.without_trailing_zeros(format!("{:.*}", places, o.round_value(area)));
            if show { o.with_unit(number, unit) } else { number }
        }
        Holds::Volume => {
            let (volume, unit) = display.volume(units, x);
            let places = usize::from(o.decimals.unwrap_or_else(|| q.default_decimals()));
            let number = o.without_trailing_zeros(format!("{:.*}", places, o.round_value(volume)));
            if show { o.with_unit(number, unit) } else { number }
        }
        Holds::Angle => {
            let places = usize::from(o.decimals.unwrap_or_else(|| q.default_decimals()));
            let number = o.without_trailing_zeros(format!("{:.*}", places, o.round_value(x)));
            if show { o.with_unit(number, "°") } else { number }
        }
        _ => raw.to_string(),
    }
}

/// What was typed for a family's value of `kind`, as the mm, mm² or mm³ the family stores: a plain number.
pub(crate) fn family_typed(kind: Holds, text: &str, units: Units) -> Result<String, String> {
    let typed = text.trim();
    if typed.is_empty() {
        return Ok(String::new());
    }
    match kind {
        Holds::Length => units.parse(typed).map(plain).ok_or_else(|| tf("`{}` is not a length", &[typed])),
        Holds::Area => area_mm2(typed, units).map(plain).ok_or_else(|| tf("`{}` is not an area", &[typed])),
        Holds::Volume => volume_mm3(typed, units).map(plain).ok_or_else(|| tf("`{}` is not a volume", &[typed])),
        Holds::Angle => number(typed.trim_end_matches('°').trim()).map(plain).ok_or_else(|| tf("`{}` is not an angle", &[typed])),
        _ => Ok(typed.to_string()),
    }
}

/// An area parameter's value, m² in the model, in the project's units.
fn area_shown(v: &Value, f: &Format) -> String {
    v.as_f64().map_or_else(String::new, |x| {
        let (area, unit) = f.display.area(f.units, x * 1e6);
        f.render(bimcraft_core::units::Quantity::Area, format!("{area:.2}"), "0.00", unit)
    })
}

/// A project parameter's value of `kind` as a field shows it: lengths and areas in `units`. Not for yes or no, a checkbox.
pub(crate) fn parameter_shown(kind: ParameterKind, v: &Value, m: &Model, show_units: bool) -> String {
    let f = Format::of(m, show_units);
    match kind {
        ParameterKind::Area => area_shown(v, &f),
        // Read whole by the dialog's OK: what the units round away is said in mm, so a value left alone keeps itself.
        ParameterKind::Length => v.as_f64().map_or_else(String::new, |x| shown(Length, &json!(x), &f)),
        ParameterKind::Volume => shown(VolumeShown, v, &f),
        ParameterKind::Angle => shown(Angle, v, &f),
        ParameterKind::Number | ParameterKind::Integer => shown(Number, v, &f),
        ParameterKind::Text | ParameterKind::YesNo => shown(Text, v, &f),
    }
}

/// What was typed for a project parameter of `kind`, as the value commands take; blank, none.
pub(crate) fn parameter_parsed(kind: ParameterKind, typed: &str, units: Units) -> Result<Value, String> {
    if typed.trim().is_empty() {
        return Ok(Value::Null);
    }
    match kind {
        ParameterKind::Area => area_parsed(typed, units),
        ParameterKind::Volume => volume_parsed(typed, units),
        ParameterKind::Angle => angle_parsed(typed),
        ParameterKind::Length => parse(Length, typed, units),
        ParameterKind::Number | ParameterKind::Integer => parse(Number, typed, units),
        ParameterKind::Text | ParameterKind::YesNo => parse(Text, typed, units),
    }
}

/// A slope typed, as the degrees the model stores: `30°`, `5%`, or in the project's slope unit.
fn parse_slope(s: &str, f: &Format) -> Result<Value, String> {
    let typed = s.trim();
    let percent = typed.ends_with('%');
    let degrees = typed.ends_with('°') || (!percent && f.display.slope.unwrap_or_default() == bimcraft_core::units::SlopeUnit::Degrees);
    let value = number(typed.trim_end_matches(['°', '%']).trim()).ok_or_else(|| tf("`{}` is not a slope", &[typed]))?;
    Ok(json!(if degrees { value } else { (value / 100.0).atan().to_degrees() }))
}

fn shown(kind: Kind, v: &Value, f: &Format) -> String {
    let each = |g: &dyn Fn(f64) -> String| match v {
        Value::Array(a) => a.iter().filter_map(Value::as_f64).map(g).collect::<Vec<_>>().join(", "),
        v => v.as_f64().map_or_else(String::new, g),
    };
    let q = bimcraft_core::units::Quantity::Length;
    let unit = if f.units.imperial() { "" } else { f.units.name() };
    let zero_length = f.units.length_to(0.0, f.decimals);
    // A length: what the project's places show and the format asks for.
    let length = |x: f64| {
        let x = f.rounded(x);
        f.render(q, f.units.length_to(x, f.decimals), &zero_length, unit)
    };
    let read_length = length;
    match kind {
        Outline => match v {
            Value::Array(corners) => {
                let corner = |p: &Value| Some(format!("{}, {}", length(p.get(0)?.as_f64()?), length(p.get(1)?.as_f64()?)));
                corners.iter().filter_map(corner).collect::<Vec<_>>().join("; ")
            }
            _ => String::new(),
        },
        Length | LengthIf | Height | Limit(_) | Point => each(&length),
        LengthShown => each(&read_length),
        MetresShown => each(&|x| read_length(x * 1000.0)),
        AreaShown => each(&|x| {
            let q = bimcraft_core::units::Quantity::Area;
            let (area, unit) = f.display.area(f.units, x * 1e6);
            let number = format!("{:.*}", f.places(q), f.round_for(q, area));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        Mm2Shown => each(&|x| {
            let q = bimcraft_core::units::Quantity::Area;
            let (area, unit) = f.display.area(f.units, x);
            let number = format!("{:.*}", f.places(q), f.round_for(q, area));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        VolumeShown => each(&|x| {
            let q = bimcraft_core::units::Quantity::Volume;
            let (volume, unit) = f.display.volume(f.units, x * 1e9);
            let number = format!("{:.*}", f.places(q), f.round_for(q, volume));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        Mm3Shown => each(&|x| {
            let q = bimcraft_core::units::Quantity::Volume;
            let (volume, unit) = f.display.volume(f.units, x);
            let number = format!("{:.*}", f.places(q), f.round_for(q, volume));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        Weight => each(&|x| {
            let (weight, unit) = f.units.weight(x);
            with_unit(format!("{}", (weight * 100.0).round() / 100.0 + 0.0), unit, f.show_units)
        }),
        Ratio => each(&|x| {
            let q = bimcraft_core::units::Quantity::MassDensity;
            let (ratio, unit) = f.display.mass_density(x);
            let number = format!("{:.*}", f.places(q), f.round_for(q, ratio));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        Angle => each(&|x| {
            let q = bimcraft_core::units::Quantity::Angle;
            let (degrees, unit) = f.display.angle(x);
            let number = format!("{:.*}", f.places(q), f.round_for(q, degrees));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        RoofPitch => each(&roof_pitch_text),
        Slope => each(&|x| {
            let q = bimcraft_core::units::Quantity::Slope;
            let (value, unit) = f.display.slope(x);
            let number = format!("{:.*}", f.places(q), f.round_for(q, value));
            f.render(q, number, &format!("{:.*}", f.places(q), 0.0), unit)
        }),
        Values => each(&read_length),
        _ => text(v),
    }
}

/// What was typed into a field of `kind`, as the value `modify` takes: lengths in `units`.
fn parse(kind: Kind, s: &str, units: Units) -> Result<Value, String> {
    let length = |typed: &str| units.parse(typed).ok_or_else(|| tf("`{}` is not a length", &[typed.trim()]));
    match kind {
        Number => number(s).map(|x| json!(x)).ok_or_else(|| tf("`{}` is not a number", &[s])),
        RoofPitch => roof_pitch(s).map(|x| json!(x)).ok_or_else(|| t("Degrees or pitch (6:12, 6/12 or 50%)").to_string()),
        Angle => angle_parsed(s),
        Length | LengthIf | Height => length(s).map(|x| json!(x)),
        Limit(_) if s.trim().is_empty() => Ok(Value::Null),
        Limit(_) => length(s).map(|x| json!(x)),
        NumberOr(_) if s.trim().is_empty() => Ok(Value::Null),
        NumberOr(_) => parse(Number, s, units),
        AreaShown => area_parsed(s, units),
        Mm2Shown => area_mm2_parsed(s, units),
        VolumeShown => volume_parsed(s, units),
        Mm3Shown => volume_mm3_parsed(s, units),
        Outline if s.trim().is_empty() => Ok(Value::Null),
        Outline => s.split(';').map(|corner| parse(Point, corner, units)).collect::<Result<Vec<_>, _>>().map(Value::Array),
        // Lengths with feet and inches hold spaces: a comma parts x from y.
        Point => match s.split(',').collect::<Vec<_>>()[..] {
            [x, y] => Ok(json!([length(x)?, length(y)?])),
            _ => Err(tf("`{}` is not a point; type x, y", &[s])),
        },
        PaperPoint => match s.split([',', ' ']).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>()[..] {
            [x, y] if number(x).is_some() && number(y).is_some() => Ok(json!([number(x), number(y)])),
            _ => Err(tf("`{}` is not a point; type x, y in mm", &[s])),
        },
        _ => Ok(json!(s)),
    }
}

/// A drop-down of `options`, named by `label`; the one picked, if it changed.
pub(crate) fn combo(ui: &mut Ui, salt: (Id, &str), label: UiId, current: &str, options: &[String]) -> Option<String> {
    let mut picked = None;
    let c = ComboBox::from_id_salt(salt).selected_text(current).width(ui.available_width()).truncate().show_ui(ui, |ui| {
        for o in options {
            if ui.selectable_label(o == current, o).clicked() && o != current {
                picked = Some(o.clone());
            }
        }
    });
    c.response.labelled_by(label);
    picked
}

/// [`combo`] of line styles: each row with a sample of the line its style draws (`linestyles::style_row`); `options` that
/// aren't a style (Invisible) have none.
fn style_combo(ui: &mut Ui, salt: (Id, &str), label: UiId, current: &str, options: &[String], model: &Model) -> Option<String> {
    let mut picked = None;
    let c = ComboBox::from_id_salt(salt).selected_text(current).width(ui.available_width()).truncate().show_ui(ui, |ui| {
        for o in options {
            if crate::linestyles::style_row(ui, model, model.line_styles.get(o), o == current, o) && o != current {
                picked = Some(o.clone());
            }
        }
    });
    c.response.labelled_by(label);
    picked
}

/// A button across a value cell, as wide as the drop-downs beside it, its text centred: Edit…, a view template's name.
pub(crate) fn wide_button(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add_sized([ui.available_width(), ui.spacing().interact_size.y], Button::new(text).truncate())
}

/// Element `id` as a link, by its category and its id: whether it was clicked, to select it.
pub(crate) fn link(ui: &mut Ui, model: &Model, id: Id) -> bool {
    let category = model.elements.get(id).map_or("element", |e| e.category());
    let text = format!("{} {id}", lang::category(category, false));
    let r = ui.link(&text);
    // egui's selectable text gives the link's node a label's role: a link's again, for screen readers.
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, &text));
    r.clicked()
}

/// A parameter group's header: a bar across the palette that folds the group, as Revit's do.
/// Whether it was clicked.
pub(crate) fn group_header(ui: &mut Ui, group: &str, open: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::CollapsingHeader, true, open, group));
    let p = ui.painter();
    p.rect_filled(r, 0.0, if response.hovered() { pal().hover_fill } else { pal().bar });
    p.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, group, FontId::proportional(13.0), pal().text);
    // A chevron on the right, pointing down while the group is open.
    let c = pos2(r.right() - 12.0, r.center().y);
    let chevron =
        if open { [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)] } else { [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)] };
    p.add(Shape::line(chevron.iter().map(|d| c + *d).collect(), Stroke::new(1.5, pal().icon)));
    if response.has_focus() {
        p.rect_stroke(r, 0.0, crate::style::focus_ring(), StrokeKind::Inside);
    }
    response.clicked()
}

/// A group's rows under its header: names on the left and values on the right, half the palette each, as Revit's columns, so a
/// long name wraps rather than pushing its field past the palette's edge.
pub(crate) fn grid(ui: &mut Ui, id: impl egui::AsIdSalt, add: impl FnOnce(&mut Ui)) {
    Frame::new().inner_margin(Margin { left: 8, right: 0, top: 2, bottom: 6 }).show(ui, |ui| {
        // Room left for the palette's scroll bar: one that comes would otherwise push the rows past the card.
        let half = (ui.available_width() - ui.spacing().item_spacing.x - ui.spacing().scroll.bar_width) / 2.0;
        Grid::new(id).num_columns(2).min_col_width(half).max_col_width(half).show(ui, add);
    });
}

/// The palette's Apply. Fields commit on Enter or when they lose the keyboard, which a click here does.
fn apply(ui: &mut Ui) {
    let _ = ui.button(t("Apply"));
}

/// What the palette shows.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Subject {
    Element(Id),
    /// Several selected elements, all of a category.
    Elements(&'static str),
    /// Several selected elements of different categories: how many.
    Mixed(usize),
    /// The elements a tool places, of a category.
    New(&'static str),
    Plan(Id),
    CeilingPlan,
    View3D,
    Schedule,
}

/// A type's layer as typed: what it does, what it's made of, how thick, whether it's variable (a floor's or a roof's),
/// whether the framing members stand in it (a structure layer of a wall's, a floor's or a roof's), and the length its
/// thickness opened with.
type LayerRow = (Function, String, String, bool, bool, OriginalLength);

/// The text a length field opened with and its unrounded value. Keep both: the project's display
/// may round, and parsing even precise text intentionally rounds newly typed input to a micron.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OriginalLength {
    text: String,
    value: f64,
    pub(crate) edited: bool,
}

impl OriginalLength {
    fn new(m: &Model, value: f64) -> Self {
        Self { text: m.field(value), value, edited: false }
    }

    fn parse(&self, units: Units, typed: &str) -> Option<f64> {
        if !self.edited && typed == self.text { Some(self.value) } else { units.parse(typed) }
    }
}

/// The categories whose types have layers: a wall's from its exterior in, the others' from the top down.
const LAYERED: [&str; 5] = ["wall", "floor", "roof", "ceiling", "ramp"];

/// What a layer does, as the layer editor names it.
const FUNCTIONS: [(Function, &str); 5] = [
    (Function::Structure, msg!("Structure")),
    (Function::Substrate, msg!("Substrate")),
    (Function::Thermal, msg!("Thermal")),
    (Function::Membrane, msg!("Membrane")),
    (Function::Finish, msg!("Finish")),
];

fn function_name(f: Function) -> &'static str {
    FUNCTIONS.iter().find(|(g, _)| *g == f).map_or("Structure", |(_, n)| n)
}

/// A staged type parameter: group, field, label, text, and original length (unused for angles).
pub(crate) type TypeField = (&'static str, &'static str, &'static str, String, OriginalLength);

/// A type's value of one of the project's type parameters, as typed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypeValue {
    name: String,
    kind: ParameterKind,
    group: String,
    read_only: bool,
    was: String,
    typed: String,
}

/// The palette's groups for what a family's parameter holds, by the names [`BimApp::component_parameters`] lists.
/// A parameter's value as the palette and Type Properties show it.
fn value_shown(kind: ParameterKind, v: &Value, f: &Format) -> String {
    match kind {
        ParameterKind::YesNo if v.as_bool().unwrap_or(false) => t("Yes").to_string(),
        ParameterKind::YesNo => t("No").to_string(),
        ParameterKind::Length => shown(Length, v, f),
        ParameterKind::Area => area_shown(v, f),
        ParameterKind::Volume => shown(VolumeShown, v, f),
        ParameterKind::Angle => shown(Angle, v, f),
        ParameterKind::Text => shown(Text, v, f),
        ParameterKind::Number | ParameterKind::Integer => shown(Number, v, f),
    }
}

/// The project's type parameters for types of `category`, with what the type `guid` holds of each.
fn type_values(m: &Model, category: &str, guid: Option<Guid>, show_units: bool) -> Vec<TypeValue> {
    let f = Format::of(m, show_units);
    m.parameters
        .iter()
        .filter(|(_, p)| p.scope == Scope::Type && p.categories.iter().any(|c| c == category))
        .map(|(n, p)| {
            let v = guid.and_then(|g| p.type_values.get(&g)).cloned().unwrap_or(Value::Null);
            let typed = match p.kind {
                ParameterKind::YesNo => (if v.as_bool().unwrap_or(false) { "1" } else { "0" }).to_string(),
                ParameterKind::Text => shown(Text, &v, &f),
                _ => value_shown(p.kind, &v, &f),
            };
            TypeValue {
                name: n.clone(),
                kind: p.kind,
                group: p.group.as_ref().map(|u| u.label().to_string()).unwrap_or_default(),
                read_only: p.read_only,
                was: typed.clone(),
                typed,
            }
        })
        .collect()
}

/// The rows of a Type Properties table for `values`, each under its group, or Project Parameters.
fn type_value_rows(tb: &mut typeprops::Table, values: &mut [TypeValue], f: &Format) {
    let mut groups: Vec<String> = values.iter().map(|v| v.group.clone()).collect();
    groups.sort();
    groups.dedup();
    for g in groups {
        tb.group(if g.is_empty() { "Project Parameters" } else { g.as_str() });
        for v in values.iter_mut().filter(|v| v.group == g) {
            match v.kind {
                _ if v.read_only && v.kind == ParameterKind::YesNo => tb.shown(&v.name, t(if v.typed == "1" { "Yes" } else { "No" })),
                _ if v.read_only => tb.shown(&v.name, &v.typed),
                ParameterKind::YesNo => {
                    let mut on = v.typed == "1";
                    tb.check(&v.name, &mut on);
                    v.typed = (if on { "1" } else { "0" }).to_string();
                }
                ParameterKind::Length => tb.text(&v.name, &mut v.typed, if f.show_units { f.units.name() } else { "" }),
                ParameterKind::Area => tb.text(&v.name, &mut v.typed, if f.show_units { f.display.area(f.units, 0.0).1 } else { "" }),
                ParameterKind::Volume => tb.text(&v.name, &mut v.typed, if f.show_units { f.display.volume(f.units, 0.0).1 } else { "" }),
                ParameterKind::Angle => tb.text(&v.name, &mut v.typed, if f.show_units { "°" } else { "" }),
                _ => tb.text(&v.name, &mut v.typed, ""),
            }
        }
    }
}

/// A value of a parameter of `kind` as a field shows it to be typed over.
pub(crate) fn parameter_text(kind: ParameterKind, v: &Value, m: &Model, show_units: bool) -> String {
    let f = Format::of(m, show_units);
    match kind {
        ParameterKind::YesNo => (if v.as_bool().unwrap_or(false) { "1" } else { "0" }).to_string(),
        ParameterKind::Area => area_shown(v, &f),
        ParameterKind::Volume => shown(VolumeShown, v, &f),
        ParameterKind::Angle => shown(Angle, v, &f),
        ParameterKind::Length => shown(Length, v, &f),
        ParameterKind::Text => shown(Text, v, &f),
        ParameterKind::Number | ParameterKind::Integer => shown(Number, v, &f),
    }
}

/// What is typed for a parameter of `kind` as its value: nothing typed, none. Or why it isn't one.
pub(crate) fn parameter_value(kind: ParameterKind, typed: &str, units: Units) -> Result<Value, String> {
    match kind {
        _ if typed.trim().is_empty() => Ok(Value::Null),
        ParameterKind::YesNo => Ok(json!(typed == "1")),
        ParameterKind::Area => area_parsed(typed, units),
        ParameterKind::Volume => volume_parsed(typed, units),
        ParameterKind::Angle => angle_parsed(typed),
        ParameterKind::Length => parse(Length, typed, units),
        ParameterKind::Text => Ok(json!(typed)),
        ParameterKind::Number | ParameterKind::Integer => parse(Number, typed, units),
    }
}

/// What `type_parameter` takes for the values changed: emptied, a value is taken away. Or why one isn't what it holds.
fn type_value_changes(values: &[TypeValue], units: Units) -> Result<serde_json::Map<String, Value>, String> {
    let mut out = serde_json::Map::new();
    for v in values.iter().filter(|v| v.typed != v.was && !v.read_only) {
        let value = match v.kind {
            _ if v.typed.trim().is_empty() => Value::Null,
            ParameterKind::YesNo => json!(v.typed == "1"),
            ParameterKind::Area => area_parsed(&v.typed, units).map_err(|e| format!("{}: {e}", v.name))?,
            ParameterKind::Volume => volume_parsed(&v.typed, units).map_err(|e| format!("{}: {e}", v.name))?,
            ParameterKind::Angle => angle_parsed(&v.typed).map_err(|e| format!("{}: {e}", v.name))?,
            ParameterKind::Length => parse(Length, &v.typed, units).map_err(|e| format!("{}: {e}", v.name))?,
            ParameterKind::Text => json!(v.typed),
            _ => parse(Number, &v.typed, units).map_err(|e| format!("{}: {e}", v.name))?,
        };
        out.insert(v.name.clone(), value);
    }
    Ok(out)
}

/// The interface's name for an automatic title block field.
fn auto_field_label(key: &str) -> String {
    t(match key {
        "PROJECT" => "Project",
        "PROJECT_NUMBER" => "Project number",
        "BUILDING" => "Building",
        "ORGANIZATION" => "Organization",
        "SHEET_NAME" => "Sheet name",
        "SHEET_INDEX" => "Sheet index",
        "SHEET_COUNT" => "Sheet count",
        "PAPER" => "Paper",
        "SCALE" => "Scale",
        "DATE" => "Date",
        "REVISION" => "Revision",
        "CLIENT" => "Client",
        "PROJECT_ADDRESS" => "Address",
        "PROJECT_STATUS" => "Status",
        "ISSUE_DATE" => "Issue date",
        "AUTHOR" => "Author",
        "ORGANIZATION_DESCRIPTION" => "Organization description",
        _ => key,
    })
    .to_string()
}

impl BimApp {
    /// Commands a Type Properties dialog runs together: one undo step. Whether they were done; why not in `error`.
    fn run_type_commands(&mut self, commands: Vec<(&'static str, Value)>, error: &mut Option<String>) -> bool {
        if let [(id, p)] = commands.as_slice() {
            return self.run_for_type(id, p.clone(), error);
        }
        // Through the funnel, so a guest's change goes to the host as one undo step there too.
        match self.exec_batch("Type Properties", &commands) {
            Ok(_) => {
                self.status = Status::default();
                *error = None;
                true
            }
            Err(e) => {
                self.status = Status { text: e.clone(), error: true };
                *error = Some(e);
                false
            }
        }
    }
}

/// The Type Properties dialog: a type of a category, and its parameters as typed; a layered
/// type's layers, too.
pub(crate) struct TypeDialog {
    category: &'static str,
    name: String,
    /// Whether the user's setting shows units in values when this dialog was opened.
    show_units: bool,
    /// The elements that were on the type when the dialog opened; OK puts them on the type shown.
    elements: Vec<Id>,
    fields: Vec<TypeField>,
    /// A corner mullion type's Auto Rotation; none for the rest.
    auto_rotation: Option<bool>,
    /// A new name being typed, for a duplicate or a rename.
    naming: Naming,
    /// What stopped OK, Apply, Duplicate or Rename.
    pub(crate) error: Option<String>,
    /// A layered type's layers, exterior or top first, as typed, and as they were: changed, they
    /// make it.
    layers: Vec<LayerRow>,
    layers_were: Vec<LayerRow>,
    /// A run type's section: whether it is round (then it has a diameter and no depth) and what it is made of ("" for nothing).
    /// A curtain panel's or a mullion's too, which is never round.
    shape: Option<(bool, String)>,
    /// A room type's own: its rooms' floor and ceiling, and their colour on plans.
    pub(crate) room: Option<RoomRows>,
    /// A framing type's own: its spacing, plates, openings, joins, material and stock.
    pub(crate) framing: Option<FramingRows>,
    /// A wall's, floor's or roof's framing type, as picked and as it was ("" for none): every element of the type is framed
    /// with it.
    pub(crate) wall_framing: Option<(String, String)>,
    /// A framing type's dialog opened from a wall type's Framing: that wall type, which OK frames with the type shown.
    pub(crate) framing_for: Option<String>,
    /// A Framing System type's own: the one Framing Rule it follows.
    pub(crate) system: Option<SystemRows>,
    /// A dialog opened from this one (a Framing Rule from its Framing System type): this one, to return to when it closes.
    pub(crate) back: Option<Box<TypeDialog>>,
    /// The type's values of the project's type parameters, as typed.
    project: Vec<TypeValue>,
    /// A stair type's rules and how its stairs show in plan.
    stair: Option<crate::stairtype::StairDraft>,
    /// A ramp type's structure and how plans draw it.
    ramp: Option<crate::stairtype::RampDraft>,
    /// A curtain wall type's pattern and how thick that makes it: it has no fields or layers to type.
    curtain: Option<(bimcraft_core::curtain::CurtainLayout, f64)>,
    /// A railing type as it is: its parts are made in Edit Railing, so it has no fields; a duplicate copies them.
    railing: Option<bimcraft_core::model::RailingType>,
    /// Its connection, straight sections and plan display, as typed.
    railing_rows: Option<crate::railingtype::RailingRows>,
}

/// A room type's parameters, as picked and typed: the floor type and the ceiling type its rooms have of their own ("" for
/// none) and how far from the room's level each is, and the colour its rooms are filled with on plans, while `fill` is on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RoomRows {
    pub(crate) floor: String,
    pub(crate) floor_offset: String,
    pub(crate) ceiling: String,
    pub(crate) ceiling_offset: String,
    pub(crate) fill: bool,
    pub(crate) colour: [u8; 3],
    original_offsets: [OriginalLength; 2],
}

/// The colours a room type's fill is picked from, beside any other.
const SWATCHES: [(&str, [u8; 3]); 5] = [
    (msg!("Sand"), [239, 227, 200]),
    (msg!("Sage"), [214, 229, 210]),
    (msg!("Sky"), [211, 227, 244]),
    (msg!("Rose"), [241, 217, 214]),
    (msg!("Lilac"), [226, 218, 240]),
];

impl RoomRows {
    fn new(m: &Model, name: &str) -> RoomRows {
        let t = m.types.room.get(name).cloned().unwrap_or_default();
        RoomRows {
            floor: t.floor.unwrap_or_default(),
            floor_offset: m.field(t.floor_offset),
            ceiling: t.ceiling.unwrap_or_default(),
            ceiling_offset: m.field(t.ceiling_offset),
            fill: t.colour.is_some(),
            colour: t.colour.unwrap_or(SWATCHES[0].1),
            original_offsets: [OriginalLength::new(m, t.floor_offset), OriginalLength::new(m, t.ceiling_offset)],
        }
    }

    /// Its rows in the table, under `group`: the finishes its rooms have, or how they look on plans.
    fn rows(&mut self, tb: &mut typeprops::Table, group: &str, m: &Model) {
        let none = t("None").to_string();
        if group == ROOM_FINISHES {
            let parts = [
                (msg!("Floor"), msg!("Floor Offset"), "floor", &mut self.floor, &mut self.floor_offset),
                (msg!("Ceiling"), msg!("Ceiling Height"), "ceiling", &mut self.ceiling, &mut self.ceiling_offset),
            ];
            for ((label, offset, category, of, typed), original) in parts.into_iter().zip(&mut self.original_offsets) {
                let options: Vec<String> =
                    std::iter::once(none.clone()).chain(m.type_names(category).into_iter().map(String::from)).collect();
                let mut shown = if of.is_empty() { none.clone() } else { of.clone() };
                tb.pick(t(label), &mut shown, &options);
                *of = if shown == none { String::new() } else { shown };
                // No floor, no offset to give it.
                if !of.is_empty() {
                    original.edited |= tb.text_changed(t(offset), typed, m.units.name(), "");
                }
            }
        } else if group == GRAPHICS {
            tb.check(t("Colour on plans"), &mut self.fill);
            let (fill, colour) = (&mut self.fill, &mut self.colour);
            tb.row(t("Colour"), |ui, l| {
                for (label, c) in SWATCHES {
                    let (rect, r) = ui.allocate_exact_size(vec2(24.0, 18.0), Sense::click());
                    let on = *fill && *colour == c;
                    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, t(label)));
                    let edge = if on { Stroke::new(2.0, pal().accent_ink) } else { Stroke::new(1.0, pal().border) };
                    ui.painter().rect(rect, 4.0, egui::Color32::from_rgb(c[0], c[1], c[2]), edge, StrokeKind::Inside);
                    if r.on_hover_text(t(label)).clicked() {
                        (*fill, *colour) = (true, c);
                    }
                }
                if ui.color_edit_button_srgb(colour).on_hover_text(t("Another colour")).labelled_by(l).changed() {
                    *fill = true;
                }
            });
        }
    }

    /// What the `type` command is given for them, or why an offset isn't a length.
    fn params(&self, p: &mut Value, units: Units) -> Result<(), String> {
        for ((key, of, offset, label, typed), original) in [
            ("floor", &self.floor, "floor_offset", msg!("Floor Offset"), &self.floor_offset),
            ("ceiling", &self.ceiling, "ceiling_offset", msg!("Ceiling Height"), &self.ceiling_offset),
        ]
        .into_iter()
        .zip(&self.original_offsets)
        {
            p[key] = if of.is_empty() { Value::Null } else { json!(of) };
            if !of.is_empty() {
                p[offset] = json!(original.parse(units, typed).ok_or_else(|| tf("{}: `{}` is not a length", &[t(label), typed]))?);
            }
        }
        p["colour"] = if self.fill { json!(self.colour) } else { Value::Null };
        Ok(())
    }
}

/// The groups a framing type's parameters are under, in order: what walls, floors and roofs share, a wall's, what floors and
/// roofs share, a floor's, a roof's, and the rest.
const FRAMING_GROUPS: [&str; 9] = [
    "Construction",
    "Walls",
    msg!("Wall Openings"),
    msg!("Wall Joins"),
    msg!("Floors and Roofs"),
    msg!("Floors"),
    msg!("Roofs"),
    "Materials and Finishes",
    "Other",
];

/// What a framing type's field holds, as typed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Typed {
    Length,
    /// A whole number of pieces.
    Count,
    /// Lengths parted by commas, or none.
    Lengths,
}

/// A framing type's typed fields: its group, its key, which of the key's pair it is (none for the key itself), its label and
/// what it holds.
const FRAMING_FIELDS: [(&str, &str, Option<usize>, &str, Typed); 17] = [
    // A wall's studs, a floor's joists and a roof's rafters alike.
    ("Construction", "spacing", None, msg!("Spacing"), Typed::Length),
    ("Construction", "thickness", None, msg!("Thickness"), Typed::Length),
    ("Construction", "depth", None, msg!("Depth"), Typed::Length),
    ("Walls", "bottom_plates", None, msg!("Bottom Plates"), Typed::Count),
    ("Walls", "top_plates", None, msg!("Top Plates"), Typed::Count),
    ("Walls", "blocking", None, msg!("Blocking Heights"), Typed::Lengths),
    ("Wall Openings", "kings", None, msg!("Kings"), Typed::Count),
    ("Wall Openings", "jacks", None, msg!("Jacks"), Typed::Count),
    ("Wall Openings", "sill_plates", None, msg!("Sill Plates"), Typed::Count),
    ("Wall Openings", "window_rough", Some(0), msg!("Window Rough Opening: Added Width"), Typed::Length),
    ("Wall Openings", "window_rough", Some(1), msg!("Window Rough Opening: Added Height"), Typed::Length),
    ("Wall Openings", "door_rough", Some(0), msg!("Door Rough Opening: Added Width"), Typed::Length),
    ("Wall Openings", "door_rough", Some(1), msg!("Door Rough Opening: Added Height"), Typed::Length),
    ("Floors and Roofs", "lap", None, msg!("Lap at Supports"), Typed::Length),
    ("Floors and Roofs", "bridging", None, msg!("Bridging Spacing"), Typed::Length),
    ("Floors and Roofs", "trimmers", None, msg!("Trimmer and Header Plies"), Typed::Count),
    ("Other", "stock", None, msg!("Stock Lengths"), Typed::Lengths),
];

/// A framing type's yes-or-no fields: its group, its key and its label.
const FRAMING_FLAGS: [(&str, &str, &str); 3] = [
    ("Floors and Roofs", "rim", msg!("Rim Joists and Eave Boards")),
    ("Floors", "under_partitions", msg!("Joists Under Partitions")),
    ("Roofs", "ridge", msg!("Ridge Board")),
];

/// How wide a framing type's picture is in its Type Properties, beside the list.
const FRAMING_PICTURE: f32 = 340.0;

/// A framing type's choices: its key, its group, its label, and each value with its label.
type FramingChoice = (&'static str, &'static str, &'static str, &'static [(&'static str, &'static str)]);
const FRAMING_CHOICES: [FramingChoice; 3] = [
    ("layout", "Construction", msg!("Layout"), &[("start", "Start"), ("end", "End"), ("centre", "Centre")]),
    ("corner", "Wall Joins", msg!("Corner"), &[("three_stud", msg!("Three Studs")), ("two_stud", msg!("Two Studs")), ("none", "None")]),
    ("tee", "Wall Joins", msg!("Tee Junction"), &[("studs", msg!("Backing Studs")), ("none", "None")]),
];

/// A framing type's parameters, as typed and picked, its headers among them: what the dialog doesn't change goes back as it
/// was, and a number is read back only once it is typed over, so a spacing of 406.4 shown as 406 stays 406.4. Beside them, its
/// picture (`framing_diagram`): the member picked there lights the rows that build it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FramingRows {
    was: Value,
    /// `FRAMING_FIELDS` as shown, and as typed.
    shown: Vec<String>,
    typed: Vec<String>,
    /// `FRAMING_CHOICES`' values, by their keys.
    picked: Vec<String>,
    /// `FRAMING_FLAGS`' values.
    flags: Vec<bool>,
    /// Its members' material, "" for their structure layer's.
    material: String,
    /// Its headers as typed: the widest rough opening each spans ("" for any), its depth, its plies, and whether it lies flat;
    /// and as shown.
    headers: Vec<HeaderRow>,
    headers_shown: Vec<HeaderRow>,
    /// The section each role's members take, as typed.
    sections: Vec<SectionRow>,
    /// The member picked in its picture, and whether the list is yet to scroll to its rows.
    pub(crate) part: Option<crate::framing_diagram::Part>,
    pub(crate) seek: bool,
}

/// A header as typed: up to (blank, any), depth, plies, flat.
type HeaderRow = (String, String, String, bool);

impl FramingRows {
    fn new(m: &Model, name: &str) -> FramingRows {
        let was = json!(m.types.framing.get(name).cloned().unwrap_or_default());
        let units = m.units;
        let shown: Vec<String> = FRAMING_FIELDS
            .iter()
            .map(|(_, key, at, _, kind)| {
                let v = at.map_or(&was[*key], |i| &was[*key][i]);
                match kind {
                    Typed::Length => v.as_f64().map_or_else(String::new, |x| units.length(x)),
                    Typed::Count => v.as_u64().map_or_else(String::new, |n| n.to_string()),
                    Typed::Lengths => {
                        v.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|x| units.length(x)).collect::<Vec<_>>().join(", ")
                    }
                }
            })
            .collect();
        let picked = FRAMING_CHOICES.iter().map(|(key, ..)| was[*key].as_str().unwrap_or_default().to_string()).collect();
        let flags = FRAMING_FLAGS.iter().map(|(_, key, _)| was[*key].as_bool().unwrap_or_default()).collect();
        let material = was["material"].as_str().unwrap_or_default().to_string();
        let headers: Vec<HeaderRow> = was["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| {
                (
                    h["up_to"].as_f64().map_or_else(String::new, |x| units.length(x)),
                    h["depth"].as_f64().map_or_else(String::new, |x| units.length(x)),
                    h["plies"].as_u64().unwrap_or(1).to_string(),
                    h["flat"].as_bool().unwrap_or(false),
                )
            })
            .collect();
        let sections = was["sections"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(role, s)| {
                Some(SectionRow {
                    role: role.clone(),
                    width: m.field(s["width"].as_f64()?),
                    depth: m.field(s["depth"].as_f64()?),
                    plies: s["plies"].as_u64().unwrap_or(1).to_string(),
                    plies_axis: s["plies_axis"].as_str().unwrap_or("width").to_string(),
                    material: s["material"].as_str().unwrap_or_default().to_string(),
                    density: s["density"].as_f64().map_or_else(String::new, |d| d.to_string()),
                })
            })
            .collect();
        FramingRows {
            typed: shown.clone(),
            shown,
            picked,
            flags,
            material,
            headers_shown: headers.clone(),
            headers,
            sections,
            part: None,
            seek: false,
            was,
        }
    }

    /// The labels of the rows the member picked in the picture is built by, as the list shows them.
    pub(crate) fn lit(&self) -> Vec<String> {
        self.part.map_or_else(Vec::new, |p| p.rows().iter().map(|l| t(l).to_string()).collect())
    }

    /// Its rows under `group`.
    fn rows(&mut self, tb: &mut typeprops::Table, group: &str, materials: &[String], units: Units) {
        for ((g, _, _, label, kind), typed) in FRAMING_FIELDS.iter().zip(&mut self.typed) {
            if *g == group {
                tb.text(t(label), typed, if *kind == Typed::Count { "" } else { units.name() });
            }
        }
        for ((_, g, label, values), picked) in FRAMING_CHOICES.iter().zip(&mut self.picked) {
            if *g != group {
                continue;
            }
            let options: Vec<String> = values.iter().map(|(_, n)| t(n).to_string()).collect();
            let mut shown = values.iter().find(|(k, _)| k == picked).or(values.first()).map_or("", |(_, n)| t(n)).to_string();
            tb.pick(t(label), &mut shown, &options);
            if let Some((k, _)) = values.iter().find(|(_, n)| t(n) == shown) {
                *picked = k.to_string();
            }
        }
        for ((g, _, label), on) in FRAMING_FLAGS.iter().zip(&mut self.flags) {
            if *g == group {
                tb.check(t(label), on);
            }
        }
        if group == "Sections" {
            let sections = &mut self.sections;
            tb.full(|ui| sections_editor(ui, sections, materials));
        }
        if group == "Wall Openings" {
            let lit = self.part == Some(crate::framing_diagram::Part::Header);
            let seek = lit && std::mem::take(&mut self.seek);
            let rows = &mut self.headers;
            tb.full(|ui| {
                let frame = egui::Frame::new().inner_margin(4).corner_radius(3);
                let frame = if lit { frame.fill(pal().accent.gamma_multiply(0.22)) } else { frame };
                let r = frame.show(ui, |ui| header_editor(ui, rows, units)).response;
                if seek {
                    ui.scroll_to_rect(r.rect, Some(egui::Align::Center));
                }
            });
        }
        if group == "Materials and Finishes" {
            let layer = t("By Structure Layer").to_string();
            let options: Vec<String> = std::iter::once(layer.clone()).chain(materials.iter().cloned()).collect();
            let mut shown = if self.material.is_empty() { layer.clone() } else { self.material.clone() };
            tb.pick(t("Material"), &mut shown, &options);
            self.material = if shown == layer { String::new() } else { shown };
        }
    }

    /// The type as the `type` command takes it, every field of it, or why what was typed isn't a number.
    /// The type as typed so far, for its picture: as it was where something typed isn't one yet.
    fn current(&self, units: Units) -> bimcraft_core::framing::FramingType {
        let mut p = json!({});
        let typed = self.params(&mut p, units).ok().and_then(|_| serde_json::from_value(p).ok());
        typed.or_else(|| serde_json::from_value(self.was.clone()).ok()).unwrap_or_default()
    }

    fn params(&self, p: &mut Value, units: Units) -> Result<(), String> {
        let mut v = self.was.clone();
        for ((_, key, at, label, kind), (typed, shown)) in FRAMING_FIELDS.iter().zip(self.typed.iter().zip(&self.shown)) {
            if typed == shown {
                continue;
            }
            let length = |s: &str| units.parse(s).ok_or_else(|| tf("{}: `{}` is not a length", &[t(label), s.trim()]));
            let value = match kind {
                Typed::Length => json!(length(typed)?),
                Typed::Count => {
                    json!(typed.trim().parse::<u32>().map_err(|_| tf("{}: `{}` is not a whole number", &[t(label), typed.trim()]))?)
                }
                Typed::Lengths if typed.trim().is_empty() => json!([]),
                Typed::Lengths => json!(typed.split(',').map(length).collect::<Result<Vec<_>, _>>()?),
            };
            match at {
                Some(i) => {
                    if let Some(slot) = v.get_mut(*key).and_then(|pair| pair.get_mut(*i)) {
                        *slot = value;
                    }
                }
                None => v[*key] = value,
            }
        }
        for ((key, ..), picked) in FRAMING_CHOICES.iter().zip(&self.picked) {
            v[*key] = json!(picked);
        }
        for ((_, key, _), on) in FRAMING_FLAGS.iter().zip(&self.flags) {
            v[*key] = json!(on);
        }
        v["material"] = if self.material.is_empty() { Value::Null } else { json!(self.material) };
        if self.headers != self.headers_shown {
            let length = |label: &str, s: &str| units.parse(s).ok_or_else(|| tf("{}: `{}` is not a length", &[label, s.trim()]));
            let headers = self
                .headers
                .iter()
                .map(|(up_to, depth, plies, flat)| {
                    let mut h = json!({"depth": length(t("Header Depth"), depth)?, "flat": flat});
                    h["plies"] =
                        json!(plies.trim().parse::<u32>().map_err(|_| tf("{}: `{}` is not a whole number", &[t("Plies"), plies.trim()]))?);
                    if !up_to.trim().is_empty() {
                        h["up_to"] = json!(length(t("Up To"), up_to)?);
                    }
                    Ok(h)
                })
                .collect::<Result<Vec<Value>, String>>()?;
            v["headers"] = json!(headers);
        }
        v["sections"] = sections_params(&self.sections, units)?;
        for (k, val) in v.as_object().into_iter().flatten() {
            p[k] = val.clone();
        }
        Ok(())
    }
}

/// A Framing System type's own: the one Framing Rule it follows. Every setting is that rule's, so the type adds nothing
/// beside it; Edit, New and Delete work on the rule from here.
pub(crate) struct SystemRows {
    framing_type: String,
    edit_framing: bool,
    new_framing: bool,
    delete_framing: bool,
}

/// One role's section in a Framing Rule, as typed.
#[derive(Clone, Debug, PartialEq)]
struct SectionRow {
    role: String,
    width: String,
    depth: String,
    plies: String,
    plies_axis: String,
    material: String,
    density: String,
}

impl SystemRows {
    fn new(m: &Model, name: &str) -> SystemRows {
        let t = m.types.framing_system.get(name).cloned().unwrap_or_default();
        SystemRows { framing_type: t.framing_type.unwrap_or_default(), edit_framing: false, new_framing: false, delete_framing: false }
    }

    fn rows(&mut self, tb: &mut typeprops::Table, group: &str, m: &Model, _materials: &[String]) {
        if group != "Construction" {
            return;
        }
        tb.row(t("Framing Rule"), |ui, l| {
            let names: Vec<String> = m.types.framing.keys().cloned().collect();
            let shown = if self.framing_type.is_empty() { t("None").to_string() } else { self.framing_type.clone() };
            let c = ComboBox::from_id_salt("framing-system-type-framing-type").selected_text(shown).width(180.0).show_ui(ui, |ui| {
                for name in &names {
                    ui.selectable_value(&mut self.framing_type, name.clone(), name);
                }
            });
            c.response.labelled_by(l);
            let can_edit = !self.framing_type.is_empty();
            if ui.add_enabled(can_edit, Button::new(t("Edit"))).clicked() {
                self.edit_framing = true;
            }
            if ui.button(t("New")).clicked() {
                self.new_framing = true;
            }
            if ui.add_enabled(can_edit, Button::new(t("Delete"))).clicked() {
                self.delete_framing = true;
            }
        });
    }

    fn params(&self, p: &mut Value) -> Result<(), String> {
        if self.framing_type.trim().is_empty() {
            return Err(t("Choose a Framing Rule, or make one with New").to_string());
        }
        p["framing_type"] = json!(self.framing_type);
        Ok(())
    }
}

/// The section each role's members take, row by row: a Framing Rule's own sections.
fn sections_editor(ui: &mut Ui, sections: &mut Vec<SectionRow>, materials: &[String]) {
    ui.label(RichText::new(t("The section each role's members take, by role.")).weak());
    let mut remove = None;
    Grid::new("framing-sections").num_columns(8).striped(true).spacing(vec2(6.0, 3.0)).show(ui, |ui| {
        for h in [msg!("Role"), msg!("Width"), msg!("Depth"), msg!("Plies"), msg!("Plies Axis"), msg!("Material"), msg!("Density"), ""] {
            ui.label(RichText::new(t(h)).small().strong());
        }
        ui.end_row();
        for (i, row) in sections.iter_mut().enumerate() {
            ComboBox::from_id_salt(("framing-section-role", i)).selected_text(&row.role).width(100.0).show_ui(ui, |ui| {
                for role in bimcraft_core::framing::Role::ALL {
                    ui.selectable_value(&mut row.role, role.name().to_string(), role.name());
                }
            });
            for value in [&mut row.width, &mut row.depth, &mut row.plies] {
                ui.add(TextEdit::singleline(value).desired_width(55.0));
            }
            ComboBox::from_id_salt(("framing-section-axis", i)).selected_text(&row.plies_axis).width(80.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut row.plies_axis, "width".to_string(), t("Width"));
                ui.selectable_value(&mut row.plies_axis, "depth".to_string(), t("Depth"));
            });
            ComboBox::from_id_salt(("framing-section-material", i))
                .selected_text(if row.material.is_empty() { t("None") } else { row.material.as_str() })
                .width(100.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut row.material, String::new(), t("None"));
                    for name in materials {
                        ui.selectable_value(&mut row.material, name.clone(), name);
                    }
                });
            ui.add(TextEdit::singleline(&mut row.density).desired_width(55.0));
            if ui.small_button("×").clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
    });
    if let Some(i) = remove {
        sections.remove(i);
    }
    if ui.button(t("Insert Section")).clicked() {
        sections.push(SectionRow {
            role: "stud".into(),
            width: "38".into(),
            depth: "89".into(),
            plies: "1".into(),
            plies_axis: "width".into(),
            material: String::new(),
            density: String::new(),
        });
    }
}

/// Those sections as the `type` command takes them.
fn sections_params(sections: &[SectionRow], units: Units) -> Result<Value, String> {
    let mut map = serde_json::Map::new();
    for row in sections {
        let width = units.parse(&row.width).ok_or_else(|| tf("{}: `{}` is not a length", &[t("Width"), row.width.trim()]))?;
        let depth = units.parse(&row.depth).ok_or_else(|| tf("{}: `{}` is not a length", &[t("Depth"), row.depth.trim()]))?;
        let plies = row
            .plies
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=8).contains(n))
            .ok_or_else(|| tf("{}: `{}` is not a whole number from 1 to 8", &[t("Plies"), row.plies.trim()]))?;
        let mut section = json!({"width": width, "depth": depth, "plies": plies, "plies_axis": row.plies_axis});
        if !row.material.is_empty() {
            section["material"] = json!(row.material);
        }
        if !row.density.trim().is_empty() {
            let density = row
                .density
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|d| d.is_finite() && *d >= 0.0)
                .ok_or_else(|| tf("{}: `{}` is not kg/m³ at or above zero", &[t("Density"), row.density.trim()]))?;
            section["density"] = json!(density);
        }
        map.insert(row.role.clone(), section);
    }
    Ok(Value::Object(map))
}

/// A framing type's headers, each a row: the widest rough opening it spans (blank for any, which the last should be), its depth,
/// its plies, and whether it lies flat; Add Header puts one under the last, and each can be taken away while another is left.
fn header_editor(ui: &mut Ui, rows: &mut Vec<HeaderRow>, units: Units) {
    ui.label(RichText::new(t("Headers")).strong());
    ui.label(
        RichText::new(t("The first whose Up To holds the rough opening's width is its header; blank, any width."))
            .small()
            .color(pal().muted),
    );
    let mut gone = None;
    Grid::new("framing-headers").num_columns(5).striped(true).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
        let up_to = ui.label(RichText::new(t("Up To")).color(pal().muted));
        let depth = ui.label(RichText::new(t("Header Depth")).color(pal().muted));
        let plies = ui.label(RichText::new(t("Plies")).color(pal().muted));
        ui.label(RichText::new(t("Flat")).color(pal().muted));
        ui.label("");
        ui.end_row();
        let many = rows.len() > 1;
        for (k, (u, d, p, flat)) in rows.iter_mut().enumerate() {
            ui.add_sized([80.0, 20.0], TextEdit::singleline(u).hint_text(t("any"))).labelled_by(up_to.id);
            ui.add_sized([80.0, 20.0], TextEdit::singleline(d).hint_text(units.name())).labelled_by(depth.id);
            ui.add_sized([40.0, 20.0], TextEdit::singleline(p)).labelled_by(plies.id);
            ui.checkbox(flat, "");
            if ui.add_enabled(many, Button::new(t("Delete")).small()).clicked() {
                gone = Some(k);
            }
            ui.end_row();
        }
    });
    if let Some(k) = gone {
        rows.remove(k);
    }
    if rows.len() < 8 && ui.button(t("Add Header")).clicked() {
        let last = rows.last().cloned().unwrap_or_else(|| (String::new(), units.length(184.0), "2".into(), false));
        rows.push((String::new(), last.1, last.2, last.3));
    }
}

/// The groups a room type's parameters are under.
const ROOM_FINISHES: &str = msg!("Floor and Ceiling");
const GRAPHICS: &str = msg!("Graphics");

impl TypeDialog {
    pub(crate) fn new(m: &Model, category: &'static str, name: String, elements: Vec<Id>, show_units: bool) -> TypeDialog {
        let (fields, layers) = (TypeDialog::fields(m, category, &name, show_units), TypeDialog::layers(m, category, &name));
        let auto_rotation = (category == "cornermullion").then(|| m.types.corner_mullion.get(&name).is_some_and(|t| t.auto_rotation));
        let shape = bimcraft_core::model::RUN_CATEGORIES.contains(&category).then(|| {
            let t = m.types.runs.get(category).and_then(|t| t.get(&name));
            (t.is_some_and(|t| t.round), t.map(|t| t.material.clone()).unwrap_or_default())
        });
        let shape = match category {
            "curtainpanel" => m.types.curtain_panel.get(&name).map(|t| (false, t.material.clone())),
            "mullion" => m.types.mullion.get(&name).map(|t| (false, t.material.clone())),
            "cornermullion" => m.types.corner_mullion.get(&name).map(|t| (false, t.material.clone())),
            _ => shape,
        };
        let curtain =
            (category == "wall").then(|| m.types.wall.get(&name)).flatten().and_then(|t| t.curtain.clone().map(|l| (l, t.thickness)));
        let railing = (category == "railing").then(|| m.types.railing.get(&name).cloned()).flatten();
        let fields = if curtain.is_some() || railing.is_some() { Vec::new() } else { fields };
        let name_of = name.clone();
        let project = type_values(m, category, m.library.guid(&LibKind::Type(category.to_string()), &name), show_units);
        let stair = (category == "stair").then(|| crate::stairtype::StairDraft::new(m, &name_of));
        let ramp = (category == "ramp").then(|| crate::stairtype::RampDraft::new(m, &name_of));
        TypeDialog {
            category,
            show_units,
            auto_rotation,
            name,
            elements,
            fields,
            naming: Naming::None,
            error: None,
            layers_were: layers.clone(),
            layers,
            shape,
            room: (category == "room").then(|| RoomRows::new(m, &name_of)),
            framing: (category == "framing").then(|| FramingRows::new(m, &name_of)),
            framing_for: None,
            system: (category == "framingsystem").then(|| SystemRows::new(m, &name_of)),
            back: None,
            wall_framing: (matches!(category, "wall" | "floor" | "roof") && curtain.is_none()).then(|| {
                let now = match category {
                    "wall" => m.types.wall.get(&name_of).and_then(|t| t.framing.clone()),
                    "floor" => m.types.floor.get(&name_of).and_then(|t| t.framing.clone()),
                    _ => m.types.roof.get(&name_of).and_then(|t| t.framing.clone()),
                }
                .unwrap_or_default();
                (now.clone(), now)
            }),
            project,
            stair,
            ramp,
            curtain,
            railing_rows: railing.as_ref().map(|t| crate::railingtype::RailingRows::new(m, t)),
            railing,
        }
    }

    /// What a stair type is built as, as the core names it (in tests, as the drop-down would set it).
    #[cfg(test)]
    pub(crate) fn set_construction(&mut self, to: &str) {
        if let Some(st) = &mut self.stair {
            st.set_construction(to);
        }
    }

    /// The dialog showing type `name` as the model has it now.
    fn show(&mut self, m: &Model, name: String) {
        let framing_for = self.framing_for.take();
        let back = self.back.take();
        let show_units = self.show_units;
        *self = TypeDialog::new(m, self.category, name, std::mem::take(&mut self.elements), show_units);
        self.framing_for = framing_for;
        self.back = back;
    }

    /// The type shown as the model has it now, what Edit Pattern changed among it.
    pub(crate) fn refresh(&mut self, m: &Model) {
        let name = self.name.clone();
        self.show(m, name);
    }

    /// What's typed in a field, by its key.
    #[cfg(test)]
    pub(crate) fn field_text(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|f| f.1 == key).map(|f| f.3.as_str())
    }

    /// A type's sizes, as typed: lengths in the project's units.
    fn fields(m: &Model, category: &str, name: &str, show_units: bool) -> Vec<TypeField> {
        let types = serde_json::to_value(&m.types).unwrap_or_default();
        type_rows(category)
            .iter()
            .map(|(g, k, l)| {
                // A mullion's width and depth are its profile's; a size the file leaves out (a finish of none) is 0.
                let t = type_json(&types, category, name);
                let value = match (&t[k], &t["profile"][k]) {
                    (Value::Null, Value::Null) => json!(0.0),
                    (Value::Null, v) | (v, _) => v.clone(),
                };
                // A rotation is an angle, in degrees whatever the project's units, and none is 0.
                let original = OriginalLength::new(m, value.as_f64().unwrap_or(0.0));
                if *k == "rotation" {
                    let text = if show_units { format!("{}°", original.value) } else { format!("{}", original.value) };
                    return (*g, *k, *l, text, original);
                }
                // Shown with its unit, an untouched field reads back as the length it opened with.
                if show_units && !has_length_unit(&original.text) {
                    let text = format!("{} {}", original.text, m.units.name());
                    return (*g, *k, *l, text.clone(), OriginalLength { text, ..original });
                }
                (*g, *k, *l, original.text.clone(), original)
            })
            .collect()
    }

    /// A layered type's layers, as typed: one structure layer as thick as it, without any.
    fn layers(m: &Model, category: &str, name: &str) -> Vec<LayerRow> {
        let Some((.., thickness, layers)) = m.layered_types().find(|(c, n, ..)| *c == category && *n == name) else { return Vec::new() };
        let typed =
            |l: &Layer| (l.function, l.material.clone(), m.field(l.thickness), l.variable, l.framed, OriginalLength::new(m, l.thickness));
        match layers {
            [] => vec![(Function::Structure, String::new(), m.field(thickness), false, false, OriginalLength::new(m, thickness))],
            layers => layers.iter().map(typed).collect(),
        }
    }

    /// A curtain panel's or a mullion's type.
    fn curtain_part(&self) -> bool {
        matches!(self.category, "curtainpanel" | "mullion" | "cornermullion")
    }

    /// The `type` command's parameters for the type as typed, or why they aren't lengths. Changed
    /// layers make the type, and how thick it is; `copy` sends them anyway, as a duplicate has them.
    fn params(&self, name: &str, units: Units, copy: bool) -> Result<Value, String> {
        let mut p = json!({"category": self.category, "name": name});
        if let Some(on) = self.auto_rotation {
            p["auto_rotation"] = json!(on);
        }
        // A layered type's framing: a wall's needs a Framed Structure layer; a floor's or a roof's a Structure layer, or a
        // simple type whose thickness makes one.
        if let Some((now, was)) = &self.wall_framing
            && (copy || now != was)
        {
            let stands = self.layers.iter().any(|l| l.4 && l.0 == Function::Structure);
            if !now.is_empty() && !stands {
                return Err(t("Framing: mark a Structure layer Framed for the members to stand in").to_string());
            }
            p["framing"] = if now.is_empty() { Value::Null } else { json!(now) };
        }
        let layered = copy || self.layers != self.layers_were;
        if layered {
            let layers = self.layers.iter().map(|(function, material, typed, variable, framed, original)| {
                let thickness = original.parse(units, typed).ok_or_else(|| tf("{}: `{}` is not a length", &[t("Thickness"), typed]))?;
                let mut l = json!({"function": function, "material": material.trim(), "thickness": thickness});
                if *variable {
                    l["variable"] = json!(true);
                }
                if *framed && *function == Function::Structure {
                    l["framed"] = json!(true);
                }
                Ok(l)
            });
            p["layers"] = Value::Array(layers.collect::<Result<_, String>>()?);
        }
        let round = self.shape.as_ref().is_some_and(|(round, _)| *round);
        for (_, key, label, typed, original) in self.fields.iter().filter(|(_, key, ..)| {
            !(layered && *key == "thickness") && !(round && *key == "depth") && self.stair.as_ref().is_none_or(|s| s.used(key))
        }) {
            if *key == "rotation" {
                let angle = typed.trim().trim_end_matches('°').trim().parse::<f64>().ok().filter(|a| a.is_finite());
                p[*key] = json!(angle.ok_or_else(|| tf("`{}` is not an angle", &[typed.trim()]))?);
                continue;
            }
            p[*key] = json!(original.parse(units, typed).ok_or_else(|| tf("{}: `{}` is not a length", &[t(label), typed]))?);
        }
        if let Some((round, material)) = &self.shape {
            if !self.curtain_part() {
                p["round"] = json!(round);
            }
            p["material"] = json!(material);
        }
        if let Some(room) = &self.room {
            room.params(&mut p, units)?;
        }
        if let Some(stair) = &self.stair {
            stair.params(&mut p, units)?;
        }
        if let Some(ramp) = &self.ramp {
            ramp.params(&mut p);
        }
        if let Some((l, _)) = &self.curtain {
            p["curtain"] = json!(l);
            p.as_object_mut().map(|o| o.remove("layers"));
        }
        if let Some(framing) = &self.framing {
            framing.params(&mut p, units)?;
        }
        if let Some(system) = &self.system {
            system.params(&mut p)?;
        }
        if let Some(r) = &self.railing {
            p["height"] = json!(r.height);
            p["spacing"] = json!(r.spacing);
            p["rails"] = json!(r.rails);
            p["posts"] = json!(r.posts);
            p["panel"] = json!(r.panel);
            p["transition"] = json!(r.transition);
        }
        if let Some(rows) = &self.railing_rows {
            rows.params(&mut p, units)?;
        }
        Ok(p)
    }
}

mod editors;
mod inspector;

/// A type's layers, exterior or top first: what each does, what it's made of (from the library),
/// how thick; with `variable` (a floor's or a roof's), which one takes up a shaped top's falls; with `framed` (a wall's, a floor's
/// or a roof's), which structure layer the framing members stand in; a new one on the outside, or on top, and each moved, or
/// taken away.
fn layer_editor(
    ui: &mut Ui,
    layers: &mut Vec<LayerRow>,
    units: Units,
    materials: &[String],
    (out, inward): (&str, &str),
    (variable, framed): (bool, bool),
    lock: Option<&str>,
) {
    ui.label(RichText::new(t("Layers")).strong());
    let mut action: Option<(usize, i8)> = None;
    let mut varied: Option<usize> = None;
    let mut marked: Option<usize> = None;
    let columns = 4 + usize::from(variable) + usize::from(framed);
    Grid::new("type-layers").num_columns(columns).striped(true).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
        let function = ui.label(RichText::new(t("Function")).color(pal().muted));
        let material = ui.label(RichText::new(t("Material")).color(pal().muted));
        let thickness = ui.label(RichText::new(t("Thickness")).color(pal().muted));
        if variable {
            ui.label(RichText::new(t("Variable")).color(pal().muted));
        }
        if framed {
            ui.label(RichText::new(t("Framing")).color(pal().muted));
        }
        ui.label("");
        ui.end_row();
        let last = layers.len().saturating_sub(1);
        for (k, (f, mat, typed, var, holds, original)) in layers.iter_mut().enumerate() {
            let c = ComboBox::from_id_salt(("layer-function", k)).selected_text(t(function_name(*f))).width(110.0).show_ui(ui, |ui| {
                for (g, n) in FUNCTIONS {
                    if ui.selectable_label(*f == g, t(n)).clicked() {
                        *f = g;
                    }
                }
            });
            c.response.labelled_by(function.id);
            let none = t("(none)");
            let shown = if mat.is_empty() { none } else { mat.as_str() };
            let c = ComboBox::from_id_salt(("layer-material", k)).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                if ui.selectable_label(mat.is_empty(), none).clicked() {
                    mat.clear();
                }
                for n in materials {
                    if ui.selectable_label(mat == n, n).clicked() {
                        mat.clone_from(n);
                    }
                }
            });
            c.response.labelled_by(material.id);
            // The layer a framing type's members stand in is as thick as its depth: shown, not typed.
            match lock.filter(|_| *holds && *f == Function::Structure) {
                Some(depth) => {
                    *typed = depth.to_string();
                    ui.add_enabled_ui(false, |ui| ui.add_sized([70.0, 20.0], TextEdit::singleline(typed)).labelled_by(thickness.id))
                        .response
                        .on_disabled_hover_text(t("As thick as the framing type's Depth"));
                }
                None => {
                    original.edited |=
                        ui.add_sized([70.0, 20.0], TextEdit::singleline(typed).hint_text(units.name())).labelled_by(thickness.id).changed();
                }
            }
            if variable
                && ui.checkbox(var, t("Variable")).on_hover_text(t("Takes up a shaped top's falls: one layer at most")).changed()
                && *var
            {
                varied = Some(k);
            }
            // Which structure layer the framing members stand in: one at most, and only a structure layer.
            if framed {
                let structure = *f == Function::Structure;
                if !structure {
                    *holds = false;
                }
                let r = ui
                    .add_enabled(structure, Checkbox::new(holds, t("Framed")))
                    .on_hover_text(t("The framing members stand in this structure layer: one layer at most"));
                if r.changed() && *holds {
                    marked = Some(k);
                }
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(k > 0, Button::new(t(out)).small()).clicked() {
                    action = Some((k, -1));
                }
                if ui.add_enabled(k < last, Button::new(t(inward)).small()).clicked() {
                    action = Some((k, 1));
                }
                if ui.add_enabled(last > 0, Button::new(t("Delete")).small()).clicked() {
                    action = Some((k, 0));
                }
            });
            ui.end_row();
        }
    });
    match action {
        Some((k, 0)) if k < layers.len() => {
            layers.remove(k);
        }
        Some((k, -1)) if k > 0 => layers.swap(k, k - 1),
        Some((k, _)) if k + 1 < layers.len() => layers.swap(k, k + 1),
        _ => {}
    }
    // One variable layer at most, and one framed: the one just ticked.
    if let Some(k) = varied {
        for (j, row) in layers.iter_mut().enumerate() {
            row.3 = j == k;
        }
    }
    if let Some(k) = marked {
        for (j, row) in layers.iter_mut().enumerate() {
            row.4 = j == k;
        }
    }
    // A finish 10 mm thick, on the exterior side.
    if ui.button(t("Insert Layer")).clicked() {
        let original = OriginalLength { text: units.length(10.0), value: 10.0, edited: false };
        layers.insert(0, (Function::Finish, String::new(), original.text.clone(), false, false, original));
    }
}

/// Type Properties for a family's type: its type parameters as typed (a length in the project's
/// units, a material's name, yes or no), what its formulas work out shown; Duplicate, OK, Cancel
/// and Apply, each a `family` command.
pub(crate) struct FamilyDialog {
    family: String,
    name: String,
    /// Whether the user's setting shows units in values when this dialog was opened.
    show_units: bool,
    /// The components that were on the type when the dialog opened; OK puts them on the type shown.
    elements: Vec<Id>,
    /// Each type parameter: name, kind, text, computed flag, group, and original length if it has one.
    fields: Vec<(String, Holds, String, bool, Under, Option<OriginalLength>)>,
    /// A new name being typed, for a duplicate or a rename.
    naming: Naming,
    /// What stopped OK, Apply, Duplicate or Rename.
    error: Option<String>,
    /// The type's values of the project's type parameters, as typed.
    project: Vec<TypeValue>,
}

impl FamilyDialog {
    pub(crate) fn new(m: &Model, family: String, name: String, elements: Vec<Id>, show_units: bool) -> FamilyDialog {
        let fields = m
            .families
            .get(&family)
            .map(|f| {
                let values = f.values(&name, &Default::default()).unwrap_or_default();
                // A length is shown in the project's decimals, which keeping its precision needs, with its unit where Show Units
                // asks and it does not say its own.
                let length = |x: f64| {
                    let o = m.display.options(bimcraft_core::units::Quantity::Length);
                    let text = o.without_trailing_zeros(m.field(x));
                    let show = o.show_units.unwrap_or(show_units) && !m.units.imperial() && !has_length_unit(&text);
                    if show { o.with_unit(text, m.units.name()) } else { text }
                };
                let typed = |p: &bimcraft_core::family::Parameter| match values.get(&p.name) {
                    Some(Val::Number(x)) if p.kind == Holds::Length => length(*x),
                    Some(Val::Number(x)) if matches!(p.kind, Holds::Area | Holds::Volume | Holds::Angle) => {
                        family_shown(p.kind, &plain(*x), m.units, show_units, &m.display)
                    }
                    Some(Val::Number(x)) if p.kind == Holds::YesNo => (if *x != 0.0 { "1" } else { "0" }).to_string(),
                    Some(Val::Number(x)) => format!("{}", (x * 1e6).round() / 1e6),
                    Some(Val::Text(t)) => t.clone(),
                    None => String::new(),
                };
                f.parameters
                    .iter()
                    .filter(|p| !p.instance)
                    .map(|p| {
                        let original = match values.get(&p.name) {
                            Some(Val::Number(x)) if p.kind == Holds::Length => {
                                Some(OriginalLength { text: length(*x), value: *x, edited: false })
                            }
                            _ => None,
                        };
                        (p.name.clone(), p.kind, typed(p), p.formula.is_some() || p.reporting, p.group(), original)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // A family's parameter tied to a project's is the family's; the rest of the project's type parameters are as for any type.
        let category = m.families.get(&family).map_or("component", |f| bimcraft_core::parameters::family_category(f.category));
        let guid = m.library.guid(&LibKind::FamilyType, &format!("{family}: {name}"));
        let own = |n: &str| m.families.get(&family).is_some_and(|f| f.parameters.iter().any(|q| q.name == n));
        let project = type_values(m, category, guid, show_units).into_iter().filter(|v| !own(&v.name)).collect();
        FamilyDialog { family, name, show_units, elements, fields, naming: Naming::None, error: None, project }
    }

    /// The dialog showing type `name` as the model has it now.
    fn show(&mut self, m: &Model, name: String) {
        let show_units = self.show_units;
        *self = FamilyDialog::new(m, self.family.clone(), name, std::mem::take(&mut self.elements), show_units);
    }

    /// The `family` command's parameters setting type `name` to the values as typed, or why they
    /// aren't what they hold.
    fn params(&self, name: &str, units: Units) -> Result<Value, String> {
        let mut set = serde_json::Map::new();
        for (key, kind, typed, _, _, original) in self.fields.iter().filter(|f| !f.3 && f.1 != Holds::FamilyType) {
            let v = match kind {
                Holds::Length => json!(
                    original
                        .as_ref()
                        .map_or_else(|| units.parse(typed), |original| original.parse(units, typed))
                        .ok_or_else(|| tf("{}: `{}` is not a length", &[key, typed]))?
                ),
                Holds::Area | Holds::Volume | Holds::Angle => {
                    json!(number(&family_typed(*kind, typed, units)?).ok_or_else(|| tf("{}: `{}` is not a number", &[key, typed]))?)
                }
                Holds::Number | Holds::Integer => {
                    json!(number(typed).ok_or_else(|| tf("{}: `{}` is not a number", &[key, typed]))?)
                }
                Holds::YesNo => json!(typed == "1"),
                Holds::Material | Holds::Text | Holds::Url | Holds::FamilyType => json!(typed),
            };
            set.insert(key.clone(), v);
        }
        Ok(json!({"name": self.family, "types": {name: set}}))
    }
}

impl BimApp {
    /// Type Properties for a family's type, while it's open.
    pub(crate) fn family_type_properties(&mut self, ctx: &Context) {
        let Some(mut d) = self.family_dialog.take() else { return };
        let model = Arc::clone(&self.session.model);
        let names: Vec<String> = model.families.get(&d.family).map(|f| f.types.keys().cloned().collect()).unwrap_or_default();
        let materials: Vec<String> = model.materials.keys().cloned().collect();
        let (mut ok, mut cancel, mut apply, mut asked) = (false, false, false, None);
        let r = Modal::new(UiId::new("family-type-properties"), t("Type Properties")).width(crate::typeprops::WIDTH).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                asked = typeprops::head(ui, "family-type", &d.family, &names, &d.name, &mut d.naming, true, true);
                let below = typeprops::foot_height(ui, d.error.is_some());
                // Each parameter under its group: its own, else the one its kind goes under.
                let groups = Under::listed(d.fields.iter().map(|f| f.4.clone()));
                typeprops::table(ui, "family-type", below, |tb| {
                    for g in groups {
                        tb.group(g.label());
                        for (key, kind, typed, computed, _, original) in d.fields.iter_mut().filter(|f| f.4 == g) {
                            match kind {
                                // What a formula works out, shown as Revit greys it.
                                _ if *computed => tb.shown(key, typed),
                                Holds::YesNo => {
                                    let mut on = typed == "1";
                                    tb.check(key, &mut on);
                                    *typed = (if on { "1" } else { "0" }).to_string();
                                }
                                Holds::Material => tb.pick(key, typed, &materials),
                                Holds::Length => {
                                    let changed = tb.text_changed(key, typed, if d.show_units { model.units.name() } else { "" }, "");
                                    if let Some(original) = original {
                                        original.edited |= changed;
                                    }
                                }
                                Holds::Angle => tb.text(key, typed, if d.show_units { "°" } else { "" }),
                                Holds::Area => tb.text(key, typed, if d.show_units { model.units.area(0.0).1 } else { "" }),
                                Holds::Volume => tb.text(key, typed, if d.show_units { model.units.volume(0.0).1 } else { "" }),
                                Holds::FamilyType => tb.shown(key, typed),
                                Holds::Number | Holds::Integer | Holds::Text | Holds::Url => tb.text(key, typed, ""),
                            }
                        }
                    }
                    let fmt = Format::of(&model, d.show_units);
                    type_value_rows(tb, &mut d.project, &fmt);
                });
                typeprops::error(ui, d.error.as_deref());
            });
            crate::popup::footer(ui, |ui| {
                (ok, cancel, apply) = typeprops::foot(ui);
            });
        });
        match asked {
            Some(Head::Switch(n)) => d.show(&model, n),
            Some(Head::Duplicate(new)) => {
                let made = match d.params(&new, model.units) {
                    Ok(p) => {
                        let copy = json!({"family": d.family, "type": d.name, "copy_to": new});
                        let more = (!d.project.is_empty()).then_some(("type_parameter", copy));
                        self.run_type_commands(std::iter::once(("family", p)).chain(more).collect(), &mut d.error)
                    }
                    Err(e) => {
                        d.error = Some(e);
                        false
                    }
                };
                if made {
                    d.show(&self.session.model, new);
                }
            }
            Some(Head::Rename(to))
                if self.run_for_type("rename_type", json!({"family": d.family, "type": d.name, "name": to}), &mut d.error) =>
            {
                if self.component.as_ref() == Some(&(d.family.clone(), d.name.clone())) {
                    self.component = Some((d.family.clone(), to.clone()));
                }
                d.show(&Arc::clone(&self.session.model), to);
            }
            Some(Head::Rename(_)) => {}
            None => {}
        }
        if apply || ok {
            let values = type_value_changes(&d.project, model.units);
            let unchanged =
                FamilyDialog::new(&model, d.family.clone(), d.name.clone(), Vec::new(), d.show_units).params(&d.name, model.units);
            let applied = match d.params(&d.name, model.units).and_then(|p| Ok((p, values?))) {
                Ok((p, values)) if values.is_empty() && unchanged.as_ref() == Ok(&p) => true,
                Ok((p, values)) => {
                    let set = json!({"family": d.family, "type": d.name, "values": values});
                    let more = (!values.is_empty()).then_some(("type_parameter", set));
                    self.run_type_commands(std::iter::once(("family", p)).chain(more).collect(), &mut d.error)
                }
                Err(e) => {
                    d.error = Some(e);
                    false
                }
            };
            ok &= applied;
            if applied {
                let name = d.name.clone();
                d.show(&Arc::clone(&self.session.model), name);
            }
        }
        if ok {
            let m = &self.session.model;
            if d.elements.is_empty() {
                self.component = Some((d.family.clone(), d.name.clone()));
            } else if self.elements_json(m, &d.elements).iter().any(|j| j["type"].as_str() != Some(d.name.as_str())) {
                self.run("modify", json!({"ids": d.elements, "type": d.name}));
            }
        }
        if !(ok || cancel || r.should_close()) {
            self.family_dialog = Some(d);
        }
    }
}

/// The angles a direction snaps to multiples of, degrees: none, or every one of these.
const ANGLE_STEPS: [f64; 6] = [0.0, 5.0, 15.0, 30.0, 45.0, 90.0];

impl BimApp {
    /// Manage > Snaps: what a picked point sticks to, and the angles a direction steps by. A change
    /// is in force at once.
    pub(crate) fn snaps_window(&mut self, ctx: &Context) {
        if !self.show_snaps {
            return;
        }
        let mut close = false;
        let r = Modal::new(UiId::new("snaps"), t("Snaps")).width(380.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(t("Object Snaps")).strong());
                let s = &mut self.snaps;
                let kinds: [(&mut bool, Snap, &str); 10] = [
                    (&mut s.endpoint, Snap::Endpoint, msg!("The ends of walls, grids and what else is drawn, and the points picked so far")),
                    (&mut s.midpoint, Snap::Midpoint, msg!("The middle of a wall, along its arc")),
                    (&mut s.intersection, Snap::Intersection, msg!("Where two walls or grids cross")),
                    (&mut s.centre, Snap::Centre, msg!("The centre of a curved wall, a column or a component")),
                    (&mut s.perpendicular, Snap::Perpendicular, msg!("The foot of the perpendicular from the last point to a wall or grid")),
                    (&mut s.quadrant, Snap::Quadrant, msg!("A circle's, an ellipse's or an arc's points along its axes: east, north, west and south")),
                    (&mut s.tangent, Snap::Tangent, msg!("Where a line from the last point touches a circle or an arc")),
                    (&mut s.nearest, Snap::Nearest, msg!("A wall's centre line, so a wall drawn on it meets it")),
                    (&mut s.annotation, Snap::Anchor, msg!("Where a note, dimension, tag, spot elevation, section or elevation mark, detail group or repeating detail is placed")),
                    (&mut s.cloud, Snap::Point, msg!("A scan's points where the plan's cut plane cuts it, to trace what was measured")),
                ];
                for (on, kind, tip) in kinds {
                    ui.checkbox(on, t(kind.name())).on_hover_text(t(tip));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = ui.label(t("Angle steps"));
                    let now = if s.angle >= 1.0 { format!("{}°", s.angle) } else { t("Off").to_string() };
                    let c = ComboBox::from_id_salt("snap-angle").selected_text(now).width(110.0).show_ui(ui, |ui| {
                        for step in ANGLE_STEPS {
                            let name = if step >= 1.0 { format!("{step}°") } else { t("Off").to_string() };
                            ui.selectable_value(&mut s.angle, step, name);
                        }
                    });
                    c.response.labelled_by(label.id).on_hover_text(t(
                        "A direction from the last point sticks to multiples of this angle, from east and from the line before; a dashed guide shows it",
                    ));
                });
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.checkbox(&mut s.alignment_guides, t("Alignment Guides")).on_hover_text(t(
                "Show temporary alignment guides (smart snapping) when drawing",
            ));
            if s.alignment_guides {
                ui.horizontal(|ui| {
                    ui.label(t("Snap tolerance"));
                    ui.add(egui::Slider::new(&mut s.alignment_tolerance, 2.0..=32.0).suffix(" px"));
                });
                ui.horizontal(|ui| {
                    let label = ui.label(t("Guide style"));
                    ComboBox::from_id_salt("guide-style").selected_text(t(self.guide_style.name())).width(110.0).show_ui(ui, |ui| {
                        for style in GuideStyle::ALL {
                            ui.selectable_value(&mut self.guide_style, style, t(style.name()));
                        }
                    })
                    .response
                    .labelled_by(label.id)
                    .on_hover_text(t("Refined draws solid plum guides and a pill badge; Classic the dashed magenta and its squares"));
                });
                ui.checkbox(&mut s.guides_from_grids, t("Guides from grids"))
                    .on_hover_text(t("A structural grid near the cursor lends its own line and direction; off, grids cast nothing"));
                ui.checkbox(&mut s.mark_on_hover, t("Mark on hover (0.45 s)"))
                    .on_hover_text(t("Resting the pointer on a point or an edge marks it as a snap reference; Q does it at once"));
                ui.checkbox(&mut s.guides_from_whole_model, t("Guides from the whole model"))
                    .on_hover_text(t("Find guides from every wall and corner in the model, not only the drawing's own context and marked references"));
                }
                ui.separator();
                ui.checkbox(&mut self.grid_snapping, t("Grid snapping"))
                    .on_hover_text(t("Applies to all views; snaps to the active view's enabled main grid or subgrid, even when hidden"));
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| close = ui.button(t("Close")).clicked());
            });
        });
        if close || r.should_close() {
            self.show_snaps = false;
        }
    }
}

impl BimApp {
    /// The rows of a filter editor, as Schedule Properties' Filter tab and the Filters dialog have
    /// them: each a field of `names`, how to compare it, and a value, with Remove, and Add Filter
    /// under them. `kind_of` says what a field holds, and `key` names the element whose field is
    /// being typed in. Whether `filters` changed.
    pub(crate) fn filter_rows(
        &mut self,
        ui: &mut Ui,
        key: Id,
        filters: &mut Vec<Filter>,
        names: &[String],
        kind_of: &dyn Fn(&str) -> schedule::Kind,
        units: Units,
    ) -> bool {
        let mut edited = false;
        Grid::new("schedule-filters").num_columns(5).spacing(vec2(8.0, 6.0)).show(ui, |ui| {
            let mut gone = None;
            for (i, f) in filters.iter_mut().enumerate() {
                let kind = kind_of(&f.field);
                // Each row's caption names its field, its comparison and its value.
                let caption = ui.label(t(if i == 0 { msg!("Filter by:") } else { msg!("And:") }));
                let c = ComboBox::from_id_salt(("filter-field", i)).selected_text(t(&f.field)).width(170.0).show_ui(ui, |ui| {
                    for n in names {
                        if ui.selectable_label(*n == f.field, t(n)).clicked() && *n != f.field {
                            (f.field, f.op, f.value) = (n.clone(), Op::HasValue, Value::Null);
                            edited = true;
                        }
                    }
                });
                c.response.labelled_by(caption.id);
                let now = OPS.iter().find(|(op, _)| *op == f.op).map_or(msg!("equals"), |(_, n)| n);
                let c = ComboBox::from_id_salt(("filter-op", i)).selected_text(t(now)).width(190.0).show_ui(ui, |ui| {
                    for (op, label) in ops(kind) {
                        if ui.selectable_label(op == f.op, t(label)).clicked() && op != f.op {
                            f.op = op;
                            let fits = match kind {
                                schedule::Kind::Text => f.value.is_string(),
                                schedule::Kind::YesNo => f.value.is_boolean(),
                                _ => f.value.is_number(),
                            };
                            if !matches!(op, Op::HasValue | Op::HasNoValue) && !fits {
                                f.value = blank(kind);
                            }
                            edited = true;
                        }
                    }
                });
                c.response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, t("Comparison")));
                match (f.op, kind) {
                    (Op::HasValue | Op::HasNoValue, _) => {
                        ui.label("");
                    }
                    (_, schedule::Kind::YesNo) => {
                        let now = if f.value.as_bool().unwrap_or(true) { "Yes" } else { "No" };
                        let c = ComboBox::from_id_salt(("filter-yes", i)).selected_text(t(now)).width(120.0).show_ui(ui, |ui| {
                            for (b, label) in [(true, "Yes"), (false, "No")] {
                                if ui.selectable_label(f.value.as_bool() == Some(b), t(label)).clicked() {
                                    f.value = json!(b);
                                    edited = true;
                                }
                            }
                        });
                        c.response.labelled_by(caption.id);
                    }
                    (_, kind) => {
                        let now = match (kind, f.value.as_f64()) {
                            (schedule::Kind::Length, Some(x)) => units.length(x),
                            (schedule::Kind::Area, Some(x)) => format!("{}", (units.area(x * 1e6).0 * 100.0).round() / 100.0),
                            _ => text(&f.value),
                        };
                        // A field of its own width: a grid cell would only be as wide as the last frame's.
                        let height = ui.spacing().interact_size.y;
                        let typed = ui
                            .allocate_ui(vec2(170.0, height), |ui| self.field(ui, key, &format!("filter.{i}"), now, caption.id, ""))
                            .inner;
                        if let Some(typed) = typed {
                            match filter_value(kind, &typed, units) {
                                Ok(v) => {
                                    f.value = v;
                                    edited = true;
                                }
                                Err(e) => self.status = Status { text: e, error: true },
                            }
                        }
                    }
                }
                if ui.button(t("Remove")).clicked() {
                    gone = Some(i);
                }
                ui.end_row();
            }
            if let Some(i) = gone {
                filters.remove(i);
                edited = true;
            }
        });
        if ui.button(t("Add Filter")).clicked()
            && let Some(first) = names.first()
        {
            filters.push(Filter { field: first.clone(), op: Op::HasValue, value: Value::Null });
            edited = true;
        }
        edited
    }
}

/// View > Schedules > Schedule/Quantities: the category picked, and the name typed.
#[derive(Default)]
pub(crate) struct NewSchedule {
    category: Option<&'static str>,
    name: String,
}

/// Schedule Properties' tabs.
const SCHEDULE_TABS: [&str; 3] = [msg!("Fields"), "Filter", msg!("Sorting/Grouping")];

/// Schedule Properties, for the schedule on screen: the tab showing, the field picked in each list
/// of the Fields tab, and a calculated field being made (its name, kind and formula).
#[derive(Default)]
pub(crate) struct ScheduleDialog {
    tab: usize,
    available: Option<String>,
    scheduled: Option<usize>,
    calculated: Option<(String, schedule::Kind, String)>,
}

/// What a calculated field comes to, as Schedule Properties names it.
const RESULTS: [(schedule::Kind, &str); 4] = [
    (schedule::Kind::Number, "Number"),
    (schedule::Kind::Length, "Length"),
    (schedule::Kind::Area, "Area"),
    (schedule::Kind::YesNo, "Yes/No"),
];

/// A filter's comparisons, as Schedule Properties says them.
const OPS: [(Op, &str); 14] = [
    (Op::Equals, "equals"),
    (Op::NotEquals, msg!("does not equal")),
    (Op::Greater, msg!("is greater than")),
    (Op::GreaterOrEqual, msg!("is greater than or equal to")),
    (Op::Less, msg!("is less than")),
    (Op::LessOrEqual, msg!("is less than or equal to")),
    (Op::Contains, msg!("contains")),
    (Op::NotContains, msg!("does not contain")),
    (Op::BeginsWith, msg!("begins with")),
    (Op::NotBeginsWith, msg!("does not begin with")),
    (Op::EndsWith, msg!("ends with")),
    (Op::NotEndsWith, msg!("does not end with")),
    (Op::HasValue, msg!("has a value")),
    (Op::HasNoValue, msg!("has no value")),
];

/// The comparisons a field holding `kind` takes: text all of them, numbers by size, yes or no
/// whether it is.
fn ops(kind: schedule::Kind) -> Vec<(Op, &'static str)> {
    let fits = |op: Op| match kind {
        schedule::Kind::Text => true,
        schedule::Kind::YesNo => matches!(op, Op::Equals | Op::NotEquals | Op::HasValue | Op::HasNoValue),
        _ => !matches!(op, Op::Contains | Op::NotContains | Op::BeginsWith | Op::NotBeginsWith | Op::EndsWith | Op::NotEndsWith),
    };
    OPS.into_iter().filter(|(op, _)| fits(*op)).collect()
}

/// A filter's value as typed, for a field holding `kind`: lengths in `units`, areas in m² or ft².
fn filter_value(kind: schedule::Kind, typed: &str, units: Units) -> Result<Value, String> {
    match kind {
        schedule::Kind::Text => Ok(json!(typed.trim())),
        schedule::Kind::Length => units.parse(typed).map(|x| json!(x)).ok_or_else(|| tf("`{}` is not a length", &[typed.trim()])),
        // Typed as the schedule shows it; kept in m².
        schedule::Kind::Area => {
            number(typed).map(|x| json!(x / units.area(1e6).0)).ok_or_else(|| tf("`{}` is not a number", &[typed.trim()]))
        }
        _ => number(typed).map(|x| json!(x)).ok_or_else(|| tf("`{}` is not a number", &[typed.trim()])),
    }
}

/// A value of a field holding `kind` that a filter can compare with, when it has none yet.
fn blank(kind: schedule::Kind) -> Value {
    match kind {
        schedule::Kind::Text => json!(""),
        schedule::Kind::YesNo => json!(true),
        _ => json!(0.0),
    }
}

/// The schedule categories as New Schedule lists them: Multi-Category is separate and first, and the
/// rest follow in the order of the names the interface shows.
pub(crate) fn new_schedule_categories() -> Vec<&'static str> {
    let mut categories = schedule::categories();
    categories.sort_by_cached_key(|cat| lang::sort_key(&lang::category(cat, true)));
    categories
}

impl BimApp {
    /// View > Schedules > Schedule/Quantities: a category and a name, and OK makes the schedule,
    /// opens it, and opens its properties on Fields.
    pub(crate) fn new_schedule_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.new_schedule.take() else { return };
        let (mut ok, mut cancel) = (false, false);
        let model = Arc::clone(&self.session.model);
        let r = Modal::new(UiId::new("new-schedule"), t("New Schedule")).width(340.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                ui.label(t("Category:"));
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    // Multi-Category first, as Revit's list has it; the rest as the window names them.
                    for cat in std::iter::once(schedule::MULTI).chain(new_schedule_categories()) {
                        if ui.selectable_label(d.category == Some(cat), lang::category(cat, true)).clicked() {
                            d.category = Some(cat);
                            // Named after it, as one of its kind there isn't yet.
                            let base = tf("{} Schedule", &[&lang::category(cat, false)]);
                            d.name = std::iter::once(base.clone())
                                .chain((2..).map(|n| format!("{base} {n}")))
                                .find(|n| {
                                    schedule::builtin(Some(n), None).is_none()
                                        && !model.elements.keys().any(|id| model.view_name(*id) == Some(n.as_str()))
                                })
                                .unwrap_or(base);
                        }
                    }
                });
                ui.add_space(6.0);
                let l = ui.label(t("Name:"));
                ui.add(TextEdit::singleline(&mut d.name).desired_width(300.0)).labelled_by(l.id);
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    cancel = ui.button(t("Cancel")).clicked();
                    ok = ui.add_enabled(d.category.is_some() && !d.name.trim().is_empty(), Button::new(t("OK"))).clicked();
                });
            });
        });
        if ok && let Some(cat) = d.category {
            let name = d.name.trim().to_string();
            if let Some(made) = self.run("schedule", json!({"name": name, "category": cat})) {
                let sheet = match (schedule::builtin(Some(&name), None), made["id"].as_u64()) {
                    (Some((cat, _)), _) => crate::SCHEDULES.iter().find(|(c, _)| *c == cat).map(|(c, _)| Sheet::Schedule(c)),
                    (None, Some(id)) => Some(Sheet::Table(id)),
                    (None, None) => None,
                };
                if let Some(sheet) = sheet {
                    self.open_sheet(sheet);
                    self.schedule_dialog = Some(ScheduleDialog::default());
                }
                return;
            }
        }
        // Refused, it stays open, the status saying why, to be named again.
        if !(cancel || r.should_close()) {
            self.new_schedule = Some(d);
        }
    }

    /// Schedule Properties, for the schedule on screen: its Fields (its category's, and calculated
    /// ones, in order, their headings and totals), its Filter and its Sorting/Grouping, as Revit's
    /// tabs have them. Each change is a `schedule` command, undone like any other.
    pub(crate) fn schedule_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.schedule_dialog.take() else { return };
        let Some((made, sc)) = self.shown_schedule() else { return };
        let model = Arc::clone(&self.session.model);
        let units = model.units;
        let cat = sc.category();
        let available = schedule::fields(&model, &cat);
        let mut fields: Vec<Field> = if sc.fields.is_empty() { schedule::defaults(&cat) } else { sc.fields.clone() };
        let kind_of = |fields: &[Field], name: &str| -> schedule::Kind {
            match fields.iter().find(|f| f.name == name && f.formula.is_some()) {
                Some(f) => f.kind.unwrap_or_default(),
                None => available.iter().find(|(n, _)| n == name).map_or(schedule::Kind::Text, |(_, k)| *k),
            }
        };
        // Every field there is to filter and sort by: its category's, then the calculated ones.
        let names: Vec<String> =
            available.iter().map(|(n, _)| n.clone()).chain(fields.iter().filter(|f| f.formula.is_some()).map(|f| f.name.clone())).collect();
        let key = made.unwrap_or(0);
        let mut change: Option<Value> = None;
        let mut close = false;
        let r = Modal::new(UiId::new("schedule-properties"), tf("Schedule Properties: {}", &[&sc.name])).width(620.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for (i, label) in SCHEDULE_TABS.iter().enumerate() {
                        if ui.selectable_label(d.tab == i, t(label)).clicked() {
                            d.tab = i;
                        }
                    }
                });
                ui.separator();
                match d.tab {
                    0 => {
                        let shown: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
                        // Revit's three columns: the fields there are, what moves them, the fields shown.
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(220.0);
                                ui.label(RichText::new(t("Available fields:")).strong());
                                ui.push_id("available", |ui| {
                                    ScrollArea::vertical().max_height(220.0).min_scrolled_height(220.0).show(ui, |ui| {
                                        ui.set_width(210.0);
                                        for (name, _) in available.iter().filter(|(n, _)| !shown.contains(n)) {
                                            if ui.selectable_label(d.available.as_ref() == Some(name), t(name)).clicked() {
                                                d.available = Some(name.clone());
                                            }
                                        }
                                    });
                                });
                            });
                            ui.vertical(|ui| {
                                ui.set_width(140.0);
                                ui.add_space(28.0);
                                let can_add = d.available.as_ref().is_some_and(|n| !shown.contains(n));
                                if ui.add_enabled(can_add, Button::new(t("Add")).min_size(vec2(130.0, 0.0))).clicked()
                                    && let Some(name) = d.available.take()
                                {
                                    fields.push(Field { name, ..Field::default() });
                                    d.scheduled = Some(fields.len() - 1);
                                    change = Some(json!({"fields": fields}));
                                }
                                let picked = d.scheduled.filter(|i| *i < fields.len());
                                if ui
                                    .add_enabled(picked.is_some() && fields.len() > 1, Button::new(t("Remove")).min_size(vec2(130.0, 0.0)))
                                    .clicked()
                                    && let Some(i) = picked
                                {
                                    fields.remove(i);
                                    d.scheduled = None;
                                    change = Some(json!({"fields": fields}));
                                }
                                ui.add_space(12.0);
                                if ui.add(Button::new(t("Calculated Value…")).min_size(vec2(130.0, 0.0))).clicked() {
                                    d.calculated = Some((String::new(), schedule::Kind::Number, String::new()));
                                }
                            });
                            ui.vertical(|ui| {
                                ui.set_width(220.0);
                                ui.label(RichText::new(t("Scheduled fields (in order):")).strong());
                                ui.push_id("scheduled", |ui| {
                                    ScrollArea::vertical().max_height(190.0).min_scrolled_height(190.0).show(ui, |ui| {
                                        ui.set_width(210.0);
                                        for (i, f) in fields.iter().enumerate() {
                                            if ui.selectable_label(d.scheduled == Some(i), t(&f.name)).clicked() {
                                                d.scheduled = Some(i);
                                            }
                                        }
                                    });
                                });
                                ui.horizontal(|ui| {
                                    let picked = d.scheduled.filter(|i| *i < fields.len());
                                    if ui.add_enabled(picked.is_some_and(|i| i > 0), Button::new(t("Move Up"))).clicked()
                                        && let Some(i) = picked
                                    {
                                        fields.swap(i, i - 1);
                                        d.scheduled = Some(i - 1);
                                        change = Some(json!({"fields": fields}));
                                    }
                                    if ui.add_enabled(picked.is_some_and(|i| i + 1 < fields.len()), Button::new(t("Move Down"))).clicked()
                                        && let Some(i) = picked
                                    {
                                        fields.swap(i, i + 1);
                                        d.scheduled = Some(i + 1);
                                        change = Some(json!({"fields": fields}));
                                    }
                                });
                            });
                        });
                        // The field picked: its heading, its totals; a calculated one's formula and kind.
                        if let Some(i) = d.scheduled.filter(|i| *i < fields.len()) {
                            ui.add_space(6.0);
                            let kind = kind_of(&fields, &fields[i].name);
                            Grid::new("schedule-field").num_columns(2).spacing(vec2(12.0, 6.0)).min_col_width(130.0).show(ui, |ui| {
                                let l = ui.label(t("Heading"));
                                let now = fields[i].heading.clone().unwrap_or_else(|| t(&fields[i].name).to_string());
                                if let Some(typed) = self.field(ui, key, &format!("heading.{i}"), now, l.id, "") {
                                    let typed = typed.trim();
                                    fields[i].heading = (!typed.is_empty() && typed != fields[i].name).then(|| typed.to_string());
                                    change = Some(json!({"fields": fields}));
                                }
                                ui.end_row();
                                if matches!(kind, schedule::Kind::Number | schedule::Kind::Length | schedule::Kind::Area) {
                                    let l = ui.label(t("Calculate totals"));
                                    let mut on = fields[i].total;
                                    let r = ui.checkbox(&mut on, "");
                                    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, t("Calculate totals")));
                                    if r.labelled_by(l.id).changed() {
                                        fields[i].total = on;
                                        change = Some(json!({"fields": fields}));
                                    }
                                    ui.end_row();
                                }
                                if let Some(formula) = fields[i].formula.clone() {
                                    let l = ui.label(t("Formula"));
                                    if let Some(typed) = self.field(ui, key, &format!("formula.{i}"), formula, l.id, "") {
                                        fields[i].formula = Some(typed.trim().to_string());
                                        change = Some(json!({"fields": fields}));
                                    }
                                    ui.end_row();
                                }
                            });
                        }
                        // A calculated value being made: its name, what it comes to, its formula.
                        let (mut add, mut drop) = (false, false);
                        if let Some((name, kind, formula)) = &mut d.calculated {
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Calculated Value")).strong());
                            Grid::new("calculated").num_columns(2).spacing(vec2(12.0, 6.0)).min_col_width(130.0).show(ui, |ui| {
                                let l = ui.label(t("Name"));
                                ui.add(TextEdit::singleline(name).desired_width(240.0)).labelled_by(l.id);
                                ui.end_row();
                                let l = ui.label(t("Type"));
                                let now = RESULTS.iter().find(|(k, _)| k == kind).map_or("Number", |(_, n)| n);
                                let c = ComboBox::from_id_salt("calculated-kind").selected_text(t(now)).width(160.0).show_ui(ui, |ui| {
                                    for (k, label) in RESULTS {
                                        ui.selectable_value(kind, k, t(label));
                                    }
                                });
                                c.response.labelled_by(l.id);
                                ui.end_row();
                                let l = ui.label(t("Formula"));
                                ui.add(TextEdit::singleline(formula).desired_width(240.0).hint_text("Area * 120")).labelled_by(l.id);
                                ui.end_row();
                            });
                            ui.horizontal(|ui| {
                                add = ui.add_enabled(!name.trim().is_empty() && !formula.trim().is_empty(), Button::new(t("OK"))).clicked();
                                drop = ui.button(t("Cancel")).clicked();
                            });
                        }
                        if drop {
                            d.calculated = None;
                        }
                        if add && let Some((name, kind, formula)) = d.calculated.clone() {
                            let mut with = fields.clone();
                            with.push(Field {
                                name: name.trim().to_string(),
                                formula: Some(formula.trim().to_string()),
                                kind: Some(kind),
                                ..Field::default()
                            });
                            change = Some(json!({"fields": with}));
                        }
                    }
                    1 => {
                        let mut filters: Vec<Filter> = sc.filters.clone();
                        if self.filter_rows(ui, key, &mut filters, &names, &|n| kind_of(&fields, n), units) {
                            change = Some(json!({"filters": filters}));
                        }
                    }
                    _ => {
                        let mut sort: Vec<Sort> = sc.sort.clone();
                        let mut edited = false;
                        Grid::new("schedule-sort").num_columns(4).spacing(vec2(8.0, 6.0)).show(ui, |ui| {
                            let mut gone = None;
                            for (i, s) in sort.iter_mut().enumerate() {
                                let caption = ui.label(t(if i == 0 { msg!("Sort by:") } else { msg!("Then by:") }));
                                let c =
                                    ComboBox::from_id_salt(("sort-field", i)).selected_text(t(&s.field)).width(170.0).show_ui(ui, |ui| {
                                        for n in &names {
                                            if ui.selectable_label(*n == s.field, t(n)).clicked() && *n != s.field {
                                                s.field = n.clone();
                                                edited = true;
                                            }
                                        }
                                    });
                                c.response.labelled_by(caption.id);
                                let now = if s.descending { msg!("Descending") } else { msg!("Ascending") };
                                let c = ComboBox::from_id_salt(("sort-way", i)).selected_text(t(now)).width(120.0).show_ui(ui, |ui| {
                                    for (down, label) in [(false, "Ascending"), (true, "Descending")] {
                                        if ui.selectable_label(s.descending == down, t(label)).clicked() && s.descending != down {
                                            s.descending = down;
                                            edited = true;
                                        }
                                    }
                                });
                                c.response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, t("Order")));
                                if ui.button(t("Remove")).clicked() {
                                    gone = Some(i);
                                }
                                ui.end_row();
                            }
                            if let Some(i) = gone {
                                sort.remove(i);
                                edited = true;
                            }
                        });
                        if ui.button(t("Add Sort")).clicked()
                            && let Some(first) = fields.first()
                        {
                            sort.push(Sort { field: first.name.clone(), descending: false });
                            edited = true;
                        }
                        if edited {
                            change = Some(json!({"sort": sort}));
                        }
                        ui.add_space(6.0);
                        let mut every = !sc.grouped;
                        if ui.checkbox(&mut every, t("Itemize every instance")).changed() {
                            change = Some(json!({"grouped": !every}));
                        }
                    }
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| close = ui.button(t("Close")).clicked());
            });
        });
        if let Some(mut p) = change {
            p["name"] = json!(sc.name);
            let done = self.run("schedule", p).is_some();
            if done && d.calculated.is_some() && d.tab == 0 {
                d.calculated = None;
            }
        }
        if !(close || r.should_close()) {
            self.schedule_dialog = Some(d);
        }
    }
}

#[cfg(test)]
mod type_list {
    use super::*;

    #[test]
    fn curtain_walls_go_in_a_section_of_their_own_and_the_rest_keep_their_order() {
        let names: Vec<String> = ["Generic", "Glazed", "Exterior", "Storefront"].map(String::from).to_vec();
        let sections = type_sections(&names, |n| matches!(n, "Glazed" | "Storefront"));
        assert_eq!(
            sections,
            vec![
                (Some("Walls"), vec!["Generic".to_string(), "Exterior".to_string()]),
                (Some("Curtain Walls"), vec!["Glazed".to_string(), "Storefront".to_string()]),
            ]
        );
    }

    #[test]
    fn with_no_curtain_wall_the_list_has_no_headings() {
        let names: Vec<String> = ["Generic", "Exterior"].map(String::from).to_vec();
        assert_eq!(type_sections(&names, |_| false), vec![(None, names.clone())]);
    }

    #[test]
    fn a_wall_type_is_a_curtain_wall_s_when_it_writes_a_pattern() {
        assert!(!is_curtain_json(&json!({"thickness": 200.0})));
        assert!(!is_curtain_json(&json!({"thickness": 200.0, "curtain": null})));
        assert!(is_curtain_json(&json!({"thickness": 200.0, "curtain": {"horizontal": {}}})));
    }
}

#[cfg(test)]
mod roof_angle_tests {
    use super::*;

    #[test]
    fn roof_angle_text_preserves_the_exact_pitch_and_degree_suffix() {
        for pitch in [roof_pitch("6:12").unwrap(), 23.123456789012345, 0.0, 75.0] {
            let displayed = shown(RoofPitch, &json!(pitch), &Format::of(&Model::new("Roof"), true));
            assert_eq!(displayed, format!("{pitch}°"));
            assert_eq!(roof_pitch(&displayed).unwrap().to_bits(), pitch.to_bits());
        }
    }

    #[test]
    fn roof_angles_accept_degrees_ratios_and_percentages_with_the_same_limits() {
        let six_in_twelve = roof_pitch("6:12").unwrap();
        for typed in ["6/12", "50%", "26.56505117707799°", " 26.56505117707799 ° "] {
            assert_eq!(roof_pitch(typed).unwrap().to_bits(), six_in_twelve.to_bits(), "{typed}");
        }
        for typed in ["76°", "-1°", "NaN°", "inf°", "6:12°", "50%°", "0:12", "0%", "400%"] {
            assert_eq!(roof_pitch(typed), None, "{typed}");
        }
        assert_eq!(roof_pitch("0°"), Some(0.0));
    }
}
