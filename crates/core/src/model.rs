//! The building model: levels, grids, walls, floors, ceilings, shafts, masses, doors, windows, rooms,
//! columns, stairs, ramps, railings and roofs, the types they use, the dimensions, tags, text notes and spot elevations annotating
//! views, the sections, elevations, schedules and 3D views looking at it, and the sheets its views
//! are placed on. Lengths are millimetres, x east, y north, z up; each level has an elevation. In
//! a section or an elevation, millimetres along its line from its start, and up; on a sheet,
//! millimetres of paper from its bottom left corner.

use bimcraft_i18n::{msg, ui_msg};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::cad::{Cad, Colors};
use crate::cloud::Cloud;
use crate::family::{Family, Piece};
pub use crate::fills::FilledRegion;
use crate::fills::{self, FillPattern, FilledRegionType};
use crate::geom::{self, P2, Region};
use crate::graphics::{self, Graphics, ViewFilter, ViewTemplate};
pub use crate::groups::{DetailGroup, ModelGroup, RepeatingDetail};
pub use crate::hosting::{FaceRole, HostRef, Hosted, ReferencePlane};
use crate::language::Language;
pub use crate::lines::DetailLine;
use crate::lines::{self, LinePattern, LineStyle};
use crate::phasing::{self, OptionSet, PhaseFilter, Status};
pub use crate::profiles::Profile;
use crate::shared::Shared;
use crate::texture::{Kind, MAX_IMAGES, Picture, Texture};
use crate::units::Units;
use crate::walls;

pub use crate::ids::{Changed, Elements, FIRST_ID, Guid, Id, Key};

/// A line in plan, through two points.
pub type Line = (P2, P2);

/// The least a section box runs on each axis, mm.
pub const MIN_SECTION_BOX: f64 = 10.0;

/// Height of a plan view's cut plane above its level, unless its view range says otherwise; rooms
/// find the walls that bound them at this height.
pub const CUT_HEIGHT: f64 = 1200.0;
/// A text note's capitals, on paper, unless told otherwise: mm.
pub const NOTE_SIZE: f64 = 2.5;
/// Wall ends closer than this join, in mm.
pub const TOL: f64 = 1.0;
/// The starter framed wall types' lap siding, mm: their outside finish.
const SIDING: f64 = 20.0;
/// Coordinates and lengths beyond 1000 km are refused.
pub const MAX_COORD: f64 = 1e9;
/// Height of a wall or room with no level above it.
pub const DEFAULT_HEIGHT: f64 = 3000.0;
/// A stair's tallest riser, its treads' depth and its width, unless told otherwise, in mm.
pub const RISER: f64 = 180.0;
pub const TREAD: f64 = 280.0;
pub const STAIR_WIDTH: f64 = 1000.0;
/// How far a railing on a stair or a ramp runs in from its edge, mm.
pub const RAILING_INSET: f64 = 50.0;
/// Balusters one railing may have.
pub const MAX_BALUSTERS: f64 = 10_000.0;
/// Risers a stair (each storey of a multistorey one) may have.
pub const MAX_RISERS: u32 = 200;
/// Names, marks and numbers longer than this are refused.
pub const MAX_TEXT: usize = 256;
/// Points one command or floor outline may carry.
pub const MAX_POINTS: usize = 10_000;
/// Height of a reflected ceiling plan's cut plane above its level: it looks up from there.
pub const CEILING_CUT: f64 = 2300.0;
/// Height of a ceiling's underside above its level, unless told otherwise.
pub const CEILING_HEIGHT: f64 = 2600.0;
/// The steepest slope a floor or a roof may have, degrees.
pub const MAX_SLOPE: f64 = 75.0;
/// The version of the project file this build writes, and the newest it reads. 22: a viewport may be turned on its
/// sheet (`angle`, degrees counter-clockwise about its `at`); a build that reads up to 20 would leave `angle` out as a
/// field it doesn't know and draw the view straight, not say "saved by a newer BIMCraft". Nothing in a file of 21
/// changes, its viewports all being at 0°. 19: a schedule may be of sheets, the
/// sheet list (`of: "sheet"`, as the Room or Level Schedule is); nothing in a file of 18 changes, but a build that reads
/// up to 18 holds `sheet` as a category schedules aren't of, and would draw its sheet list with no columns, not say
/// "saved by a newer BIMCraft". 18: a beam's or a structural column's type may
/// have a steel section (`profile`), which a build that reads up to 17 would leave out as a field it doesn't know, drawing and
/// scheduling the member as the solid rectangle or circle round its section; a family's connector may be a `pipe`,
/// `data` or `earthing` one, with no `system` (a pipe's `domain`, `flow`, `size`), and any may have a place (`at`, `direction`);
/// the starter fixtures and fittings have them; a project may hold title blocks of its own (`title_blocks`, library entries of
/// kind `title-block`; one may give the paper rectangle views are placed in by default, `drawing_area`, and draw the
/// sheet's border itself, `template_border`) and its values of their fields (`title_values`), and a sheet may name one
/// (`title_block`) and hold its values of its fields (`fields`), or name `none` to have no title block at all (no border,
/// title box or folding marks); a viewport may keep a scale of its own as its view's changes (`follow_scale: false`,
/// written only then); a wall or a run may refuse to join its neighbours (`join: false`, written only then); a dimension
/// may measure to the line across a column, square to its angle (`across`); a door's type or family may open as a gate
/// (`operation`: `sectional` or `roller`); a project may hold property lines (the `propertyline` category, a row of
/// `graphics::MODEL` that views' graphics and Object Styles may name); it may pin elements where they are (`pinned`, their
/// GUIDs); an elevation may keep the line it looks at (`reference`) and stand its mark apart from its line (`mark`); a
/// project's language may be Polish (`pl`) or Vietnamese (`vi`); a distribution board may hold its electrical data (a component's `panel`: its
/// distribution system, mains, slots and the board that supplies it); and a project may hold circuits (the `circuit`
/// category, each on its board's slots from its `number`), panel schedules (`panelschedule`) and demand factors by
/// classification (`demand_factors`). Nothing in a file of 17 changes, but a build that reads up to 17 would answer such a
/// connector, dimension, operation, property line, circuit or panel schedule, or Polish or Vietnamese, with a serde error ("unknown
/// variant", "missing field `system`") and graphics or a style of `propertyline` as a category it doesn't have, would leave
/// the title blocks and a viewport's `follow_scale` out as fields it doesn't know, drawing every sheet with the built-in
/// title box, and would silently drop `join: false` and join the element again, and the pins, letting what was pinned move,
/// and would drop an elevation's reference and mark, drawing the mark back on its line, and would leave a board's `panel`
/// and the `demand_factors` out as fields it doesn't know, a board's supply tree with them, not say "saved by a newer
/// BIMCraft". 18 also holds the Family Editor's families and what places them in a project, which a build that reads up to
/// 17 would leave out as fields it doesn't know, drawing a family without them or failing to build it and losing them on
/// saving, or refuse on opening ("unknown variant", "isn't a category views draw"), not say "saved by a newer BIMCraft"; a
/// file of 17 is brought up to 18 by [`Model::migrate`]:
///
/// - Family parameters: text, whole numbers, areas, volumes, URLs and family types, grouped (`group`), shared (`shared`, a
///   GUID) or reporting (`reporting`); a family type parameter names its category (`of`).
/// - Reference planes and lines (F2): a family has reference planes (its three datums and its own, `planes`) and reference
///   lines (`lines`), and a form is drawn on a `host`, one of them, where it named a `plane` (`xy`, `xz` or `yz`). A form on
///   `xz` swept along +y and its host, Center (Front/Back), has its normal toward -y, so such a form's `from` and `to` are
///   read negated and swapped.
/// - Sketches (F5): a form is drawn by its `sketch`, lines and arcs on its host plane, each with an id and a GUID, a revolve's
///   axis one of them; its `profile`, `circle` and `axis` are read as such lines and no longer written.
/// - Blends and sweeps (F6): a form may be a Blend (`top`, its top's sketch), a Sweep (`sweep.profile`, its `sketch` the
///   path) or a Swept Blend (`sweep.profile` and `sweep.end`), and twist (`twist`).
/// - Constraints (F7): a family's `dimensions`, with labels, locks, EQ and Align's locks, solved as a type flexes. They may
///   measure to its forms' sketch lines, their ends, circles' and arcs' centres, and to its reference lines' faces, starts and
///   ends and the forms drawn on them; measure a circle's or an arc's radius or diameter; and be angular, between reference
///   lines, reference planes and straight sketch lines, the reference lines turning and moving with them.
/// - Pivots (F7d): a reference line or a reference plane may carry a `pivot`, a point it is pinned to and turns about, its
///   swing an Angle parameter or a number of its own, within limits.
/// - Nested families (T6a): a family may nest families (`nested`, each its whole definition) and place their instances
///   (`nested_instances`).
/// - Visibility (F8): a family's forms, symbols and nested instances may carry Visibility Settings (`visibility`): the views
///   they are drawn in by the way those look, and their detail level.
/// - Void cuts (F10d): a void's `cuts` says whether it cuts the family's forms, the wall or both, and a door's or a window's
///   void cuts its wall wherever it reaches into it, whatever its place in the family's list.
/// - Subcategories: a view's graphics, a view template and the object styles may name `dooropening` and `windowopening`
///   (Doors > Opening, Windows > Opening), and a family's symbol the subcategory it is drawn in (`subcategory`).
/// - Adaptive families: a family may be adaptive (`adaptive`: its points, lines and forms), and a component may hold its
///   adaptive points' frames (`adaptive`).
/// - Work planes and hosts (T4, T16): the project has reference planes (`refplane`); a work plane-based component may be
///   hosted on one (`host`), its `at` and `offset` following the plane and its family's axes tilted with it, or on a face of a
///   wall, a floor, a ceiling or a roof (`host` `{"face": {"element", "face"}}`, Place on Face), its `uv` that face's own.
///
/// 22: a sheet or a view may hold a table, a legend or a note block (the `table` category, its
/// `kind` saying which), which a build that reads up to 21 doesn't know and would refuse. Nothing
/// in a file of 21 changes. 17: a schedule may list several categories
/// (`multicategory`, with `categories`) and a project's language may be Italian (`it`); nothing in a file of 16 changes, but a
/// build that reads up to 16 would refuse either on opening (no schedule of that category, an unknown variant), not say
/// "saved by a newer BIMCraft". 16: a 3D view may hold dimensions (the
/// `dimension3d` category), which a build that reads up to 15 doesn't know and would refuse, and Align may leave a lock,
/// which it would read as a dimension of nothing; nothing in a file of 15 changes. 15: a roof may have a slope for each edge of its
/// footprint (`slopes`) and a wall a top offset from its top constraint (`top_offset`); nothing in a file of 14 changes, but a
/// build that reads up to 14 would leave either out as a field it doesn't know, drawing the roof at one slope and the wall short
/// of its offset, not "saved by a newer BIMCraft". 14: a view's graphics, a view template and the
/// object styles may name the categories of family components (`lighting`, `outlet`, `switch`…, `graphics::COMPONENTS`) as well as
/// `component`, which names them all, and a new project starts with three view templates (Electrical Power, Lighting and Ceiling)
/// that do; nothing in a file of 13 changes, but a build that reads up to 13 would refuse one of 14 on opening ("isn't a category
/// views draw"), not say "saved by a newer BIMCraft". 13: a floor or a flat roof may have a shape
/// (`shape`: points and split lines on its top, parts), a floor's or roof's type a `variable` layer, and a spot a `slope`;
/// nothing in a file of 12 changes, but a build that reads up to 12 would answer a spot slope or a variable layer with a
/// serde error and leave a shape out as a field it doesn't know, drawing the floor flat, not "saved by a newer BIMCraft".
/// 12: a project's language may be German (`de`) or
/// Dutch (`nl`), a wall may bound no rooms (`room_bounding: false`, written only then) and a family holds `connectors` (an
/// electrical device's load, a switch); nothing in a file of 11 changes, but a build that reads up to 11 would answer one of 12
/// with a serde error ("unknown variant") or, for such a wall, leave the setting out and bound rooms by it again, and for such a
/// family drop the connectors and place the device as a load of zero, not "saved by a newer BIMCraft". 11: a project's language may be Swedish,
/// Czech or French (`sv`, `cs`, `fr`); nothing in a file of 10 changes, but a build that reads up to 10 would answer one of
/// 11 with a serde error ("unknown variant"), not "saved by a newer BIMCraft". 8: text types (`text_types`, library
/// entries of kind `text-type`); a note names its type, which holds its size, and may override parts of its formatting
/// (`override_format`, `runs`): a note of 7 has a `size`, which reading it gives a type of. 7: a project holds CAD drawings (`cads`,
/// library entries of kind `Cad`) and imports place them; nothing in a file of 6 changes, but a build that reads up to 6 would
/// answer one of 7 with a serde error, not "saved by a newer BIMCraft". 6: a project holds detailing (library kinds
/// `line-pattern`, `line-style`, `fill-pattern`, `filled-region-type` and `detail-group`; the elements `line`, `region`,
/// `detailgroup` and `repeatingdetail`; sketch parts; the model keys `line_styles`, `fill_patterns` and `region_types`);
/// nothing in a file of 5 changes, but a build that reads up to 5 would answer one of 6 with a serde error ("isn't a kind of
/// library entry", "unknown variant"), not "saved by a newer BIMCraft". 5: a project holds scans (`clouds`, library
/// entries of kind `Cloud`) and point clouds place them; nothing in a file of 4 changes, but a build that reads up to 4 would
/// answer one of 5 with a serde error, not "saved by a newer BIMCraft". 4: a line weight is a pen (0 to 16), not
/// pixels of a sheet's drawing. 3: a type's layers and a family's forms and
/// symbols hold ids and GUIDs; a family's types and parameters are library entries, and what uses them names them by GUID.
/// 2: the library has ids and GUIDs too
/// (`library`), and what names a library entry holds its GUID. 1: elements have GUIDs, ids six digits, and what points at
/// an element holds its GUID. None (0): a file from before.
/// 20 (0.12's, which every change since 19 shares; the Family Editor's unreleased builds wrote 20 to 32 too, and a file of
/// theirs stamped 20 opens as one of 0.12's, 21 and up as newer): rooms have types (`types.room`), which may name a floor type and a ceiling type, and a room holds the floor and the
/// ceiling made for it (`floor`, `ceiling`); a build that reads up to 19 would lose the links and leave the finishes behind. And
/// project parameters may be of kinds 19 doesn't know (`integer`, `area`, `volume`, `angle`), a type's (`scope`, `type_values`),
/// from a `.bimparams` dictionary (`dictionaries`), grouped under a heading of the project's own, and the project's information
/// is an element that title blocks read; a build that reads up to 19 would answer such a kind with a serde error. And a column
/// holds a `top_offset` and the roof or floor its top and its base are attached to (`attach_top`, `attach_base`), as a wall's are;
/// a build that reads up to 19 would leave them out of a file and stand the column at its own level, not "saved by a newer BIMCraft".
/// And a project has a Project Base Point, a Survey Point and named sites beside its georeference (`coordinates`), and a
/// georeference needs no coordinate reference system (`crs` may be left out); a build that reads up to 19 would refuse such a
/// georeference and lose where the project stands; and it would read spot coordinates (a spot's `coordinate`, `type`, `origin`,
/// `leader`, `shoulder` and `end`) and a level's `elevation_base` as spot elevations from the Project Base Point. A file of 19
/// needs no step: its georeference is the active site, both points at the internal origin.
/// 21 (the next release's, which every change since 0.12 shares): stairs have types (`types.stair`), a building code holds
/// them to rules (the project's `codes`: the code it chose for each of five disciplines, the amendments over it, the rules it
/// changed and its own codes; #386's `building_code`, `stair_rules` and `building_codes` are read into it, never written), and
/// a stair is drawn along a `path`, as
/// a `spiral` or by hand (`sketch`, `unsketched`), by a location `line` and `offset`, from a `base_offset` to a `top_offset`,
/// `multistorey`, with its landings' edges moved (`edges`) and its landings turned 5 to 135 degrees, of a `length` and a
/// `width` of their own, or made of `winders` and `balance`d. A dimension may measure to a stair's edge (`{"edge": n}`), and a
/// view's graphics, a view template and the object styles may name a stair's subcategories (`stairrun` to `stairheadroom`)
/// and say how stairs show in a plan (`stairs`). A build that reads up to 20 would refuse the edge ("unknown variant"), the
/// subcategories ("isn't a category views draw") and the turned landing, and leave the rest out as fields it doesn't know,
/// drawing such a stair straight, solid, shifted or a storey high, not say "saved by a newer BIMCraft". A file of 20 needs
/// no step but the stair types a project starts with, which [`Model::migrate`] gives a file without any. And model groups
/// (`model_groups`, library entries of kind `model-group`, and the `modelgroup` category) and detail groups whose members are
/// elements of their own (a group's `members`, each a slot of its type's member and the element that is it); a build that
/// reads up to 20 would leave the members out as a field it doesn't know and draw each detail group's type over its own
/// elements, twice over, and leave model groups out, not say "saved by a newer BIMCraft"; a file of 20 gets its detail
/// groups' members made after it is read (`Model::place_old_groups`).
/// And a wall's type may be a curtain wall's (`curtain`, its pattern), with curtain panel, mullion and corner mullion types
/// (`curtain_panel`, `mullion`, `corner_mullion`), and a wall may hold its curtain wall's edits (`curtain`: manual grids,
/// segments, panels and mullions changed) or stand in place of one's panel (`panel_of`); a build that reads up to 20 would read
/// a curtain wall as a solid wall and drop its edits, not say "saved by a newer BIMCraft". A file of 20 gets the starter
/// panels, mullions and corner mullions.
/// And a project holds classification tables and what their parameters take codes from (`classification`, library entries
/// of kind `classification`); a build that reads up to 20 would answer one with a serde error ("isn't a kind of library
/// entry"), not "saved by a newer BIMCraft". A file of 20 needs no step for them: it holds no tables.
/// And a project's `codes` hold the electrical demand's methods too, each utility's or country's an amendment or a code of the
/// electrical discipline; a build that reads up to 20 would leave `codes` out as a field it doesn't know, and `demand` and
/// `building_demand` would ask for a method again.
/// And a PDF publishing entry may set or omit its Creator and Producer (`creator`, `producer`, written only then); a build
/// that reads up to 20 would leave them out as fields it doesn't know, list them as left out and write its own.
/// And a note's leader takes a kind (`leader_kind`: two segments or curved); a build that reads up to 20 would leave it out
/// and draw the leader straight.
/// And a component may lie tilted on no plane (`tilt`, its family's x and z in the model), as an imported bolt through a brace
/// does; a build that reads up to 20 would leave it out without a word and stand the component up.
/// And a plan, a section or an elevation may show another view under or over it (`underlay` on a level, a plan view or a
/// section); a build that reads up to 20 would leave it out as a field it doesn't know, and draw the view without it. A file
/// of 20 has none.
/// And a family's insertion point is where the reference planes that define its origin cross (`defines_origin`), and it holds
/// the origin its instances were placed against (`placed_origin`, left out while it is the datums'): a door's or a window's
/// `offset` and `sill` are where that point stands, the middle and the bottom as before while the datums define it. A build that
/// reads up to 20 places every family by its datums and leaves `placed_origin` out as a field it doesn't know, so a file saved
/// with a moved origin shows its instances shifted from where they were drawn, and such a door or window moved along and up its
/// wall. A file of 20 needs no step: it holds no record, which is the datums, so its instances stay where they were drawn.
/// And a dimension may belong to a section or an elevation (its `view` and `level` both that view), measured between levels,
/// grids and the view's detail lines in its drawing plane; a build that reads up to 20 would resolve its references in plan or
/// drop it. A file of 20 needs no step: it holds none.
/// And the site's ground may be a toposolid (`toposolid`, with types in `types.toposolid`, which a file of 20 is given:
/// `Generic - 300mm`); a build that reads up to 20 would answer one with a serde error, not "saved by a newer BIMCraft".
/// And a grid has a type (`type`), and a project holds grid types (`grid_types`, library entries of kind `grid-type`); a grid of
/// 20 has none, and reading it as 21 gives it the type the standards name; a build that reads up to 20 would leave both out as
/// fields it doesn't know and draw every grid in the one line it had, not say "saved by a newer BIMCraft".
/// 21 also: a wall may be framed (`framing`, the name of a framing type, held by its GUID) and a project holds framing types
/// (`types.framing`, library entries of kind `type:framing`); nothing in a file of 20 changes, but a build that reads up to
/// 20 would leave a wall's `framing` and the project's framing types out of a file, unframing its walls without a word, not
/// "saved by a newer BIMCraft".
/// 21 also: a floor's `framing` and `framing_angle` (its joists worked out as a wall's studs are), and a framing type's `rim`,
/// `lap`, `bridging`, `trimmers` and `under_partitions`; 21 isn't released, so it holds them with the walls'. And a roof's
/// `framing` (its rafters worked out as a floor's joists are) and a framing type's `ridge`, held with them. And a wall's
/// `framing_edits` (its members edited one by one) and a layer's `framed` (the structure layer its type's members stand in),
/// held with them too: a build that reads up to 20 knows no framing to edit.
/// And a ramp may be drawn along a line (`path`), sketched (`sketch`, its run lines styled `ramp run`) or `flipped`; a build that
/// reads up to 20 would leave those out and lay it as one straight run. A file of 20 needs no step: it holds none.
/// 21 also: a curtain wall may have a profile and be attached at its top or base, and a pattern may be turned (`angle`) or
/// staggered (its rows' or its columns' `offsets`); curtain walls are 21's, so a file of 20 holds none of them.
/// 21 also: a section or an elevation may start seeing `near` mm past its line (`Section::near`, its near clip), as `depth` is
/// where it stops; a build that reads up to 20 would leave `near` out as a field it doesn't know and draw what it cuts away, not
/// say "saved by a newer BIMCraft". A file of 20 needs no step for it: without `near` a view starts at its line.
/// 21 also: a plan's annotation (a dimension, a tag, a note, a spot, a detail line, a filled region) may be in its reflected ceiling
/// plan (`ceiling`); a build that reads up to 20 would leave it out and draw it in the floor plan, as issue 681 found. A
/// section's or an elevation's dimension may measure to what the view sees edge on of a wall, a floor, a ceiling, a column, a
/// door or a window, its top and bottom new faces (`Face::Top`, `Face::Bottom`); a build that reads up to 20 would drop it. A file
/// of 23 needs no step: it holds none of them.
/// 21 also holds true-north arrows in plans. Older project files have none.
/// 21 also: a material's `density` (kg/m³) and `mass_per_m2` (kg/m², for a sheet), which a material takeoff weighs it by, and a
/// schedule's `takeoff` spec (a schedule of `takeoff`, counting layers rather than elements). A file of 20 holds neither, and
/// its materials are weighed by the densities their names say; a build that reads up to 20 would leave a takeoff out as a field
/// it doesn't know, not "saved by a newer BIMCraft".
pub const FORMAT: u32 = 21;
/// How far past the model a level reaches without an extent of its own, mm.
pub const LEVEL_PAST: f64 = 1000.0;

/// A level, and its floor plan: what the plan sees (its view range), and the part of it the plan
/// shows (its crop region, corners south-west then north-east; all of it without one). As a datum
/// it is a horizontal plane over its `extent`, corners south-west then north-east (without one, the
/// model's, [`LEVEL_PAST`] past it): sections and elevations draw it where they see that, and the 3D
/// view its outline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub name: String,
    pub elevation: f64,
    /// Its label's type (`elevation_types`); none, the type by default.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    #[serde(default)]
    pub view_range: ViewRange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[P2; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extent: Option<[P2; 2]>,
    /// What its plan hides and how it draws the rest.
    #[serde(default, skip_serializing_if = "Graphics::is_default")]
    pub graphics: Graphics,
    /// Whether its plan shows what the default 3D view's section box keeps, while it's on: the box's heights as its view
    /// range and its sides as its crop.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub section_box: bool,
    /// Revit's Computation Height: how far above it (mm) its rooms find the walls that bound them. Room separation lines
    /// bound them whatever it is.
    #[serde(default = "computation_height", skip_serializing_if = "is_computation_height")]
    pub computation_height: f64,
    /// What its elevation is shown from: the Project Base Point or the Survey Point. It is stored internal.
    #[serde(default, skip_serializing_if = "crate::coordinates::Origin::is_default")]
    pub elevation_base: crate::coordinates::Origin,
    /// What it shows under it, as Archicad's Trace & Reference ([`crate::underlay`]): kept while it is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underlay: Option<crate::underlay::Underlay>,
}

fn computation_height() -> f64 {
    CUT_HEIGHT
}

fn is_computation_height(x: &f64) -> bool {
    *x == CUT_HEIGHT
}

impl Level {
    pub fn new(name: impl Into<String>, elevation: f64) -> Level {
        Level {
            name: name.into(),
            elevation,
            type_name: None,
            view_range: ViewRange::default(),
            crop: None,
            extent: None,
            graphics: Graphics::default(),
            section_box: false,
            computation_height: CUT_HEIGHT,
            elevation_base: Default::default(),
            underlay: None,
        }
    }
}

pub use crate::view_range::{PlanRange, ViewRange};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub name: String,
    #[serde(rename = "type", default)]
    pub type_name: String,
    pub start: P2,
    pub end: P2,
}

/// A room separation line, as Revit's: on `level`, from `start` to `end`. It bounds rooms as a wall
/// does (two rooms in one open space, a living room and its corridor) and is nothing else: no
/// solid, no cut, no area of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomSeparator {
    pub level: Guid,
    pub start: P2,
    pub end: P2,
}

/// A named, simple closed property boundary in a level's plan. Points exclude the repeated closing corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropertyLine {
    #[serde(default)]
    pub name: String,
    pub level: Guid,
    pub points: Vec<P2>,
}

/// A solid topographic element, Revit's Toposolid: a boundary on a level, a thickness under its top, and a top shaped by
/// elevation points and split lines as a floor's is. `shape`'s points are above the flat top (`level` plus `offset`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Toposolid {
    /// Its type: the layers it is made of, and so how thick it is (`Types::toposolid`).
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    /// Its outline in plan, counter-clockwise; concave fine.
    pub boundary: Vec<P2>,
    /// How far its flat top is over its level, mm.
    #[serde(default)]
    pub offset: f64,
    /// Points and split lines on its top, a floor's (`Floor::shape`).
    #[serde(default, skip_serializing_if = "Shape::is_empty")]
    pub shape: Shape,
    /// The mm between the contour lines plans draw; 0 for none.
    #[serde(default = "contour_interval")]
    pub interval: f64,
    /// Where its top's model pattern starts, and how far it's turned, degrees: Revit's aligned and rotated pattern.
    #[serde(default, skip_serializing_if = "crate::fills::at_origin")]
    pub pattern_origin: P2,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pattern_angle: f64,
    #[serde(default)]
    pub name: String,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

fn contour_interval() -> f64 {
    1000.0
}

/// A reinforcing bar: a round bar of `diameter` mm bent along `path` (mm: x east, y north, z over `level`), of steel `grade`. It
/// reinforces `host`, a beam, a column, a footing or a floor, and goes with it; a hoop is a bar whose last point is its first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rebar {
    pub level: Guid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Guid>,
    pub path: Vec<[f64; 3]>,
    pub diameter: f64,
    #[serde(default = "default_grade")]
    pub grade: String,
    /// The part of the host's reinforcement it belongs to (`bottom`, `stirrup`, `mesh x`): what `reinforce` made it for, and
    /// replaces when it reinforces the host again. Empty for a bar drawn by hand.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layer: String,
}

fn default_grade() -> String {
    crate::rebar::GRADE.into()
}

/// A wall: its location line from `start` to `end`, straight or, turning `arc` degrees, an arc;
/// which line of the wall that is (its `location`); its exterior side to the left of start to end,
/// as Revit's, so walls drawn clockwise face out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    #[serde(rename = "type")]
    pub type_name: String,
    /// Base level.
    pub level: Guid,
    /// Ends of the location line.
    pub start: P2,
    pub end: P2,
    /// Top constraint: a level, or none for an unconnected wall `height` tall.
    #[serde(default)]
    pub top_level: Option<Guid>,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub base_offset: f64,
    /// Revit's Top Offset: with a `top_level`, its top is that level plus this many mm (below it, negative). An unconnected wall
    /// has none: it stands `height` tall.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top_offset: f64,
    /// How far it turns from its start to its end, degrees counter-clockwise: 0 straight, 180 a
    /// half circle bulging to its right.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub arc: f64,
    #[serde(default, skip_serializing_if = "is_centre")]
    pub location: Location,
    /// The roof or floor its top follows, from below, instead of its top constraint; and the one its
    /// base stands on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_top: Option<Guid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_base: Option<Guid>,
    /// Whether it bounds rooms (Revit's Room Bounding): on unless turned off, as for a low wall or a balustrade a room
    /// runs past.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub room_bounding: bool,
    /// Whether it joins its neighbours at its ends (Revit's Allow Join): on unless turned off, so its corners mitre and
    /// its ends stretch with what they meet; an unjoined wall's ends stay square and follow no one.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub join: bool,
    /// Revit's Cross-Section Slanted, Angle From Vertical: how far its faces lean from upright, degrees, toward its exterior
    /// (its left) positive, its interior negative; 0 upright. It leans about its location line at its base.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slant: f64,
    /// Revit's Edit Profile: a straight, upright wall's shape in elevation in place of the rectangle from its base to its top.
    /// Loops of `[along, up]` mm, along its location line from its start and up from its base; the first is its outline and any
    /// others are holes in it. Empty, the rectangle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<Vec<P2>>,
    /// A curtain wall's edits, apart from its type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curtain: Option<crate::curtain::CurtainEdits>,
    /// The curtain wall and cell it stands in place of a panel in: kept fitted to that, it joins nothing and bounds no room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_of: Option<crate::curtain::PanelOf>,
    /// Its framing members edited by hand ([`crate::framing::edit`]): each by its key, given another size or left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub framing_edits: Vec<crate::framing::edit::MemberEdit>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// The shape another program drew it in (a Revit wall's own geometry: its corners, its lean, the outline it was edited to, the
    /// holes its doors and windows cut), drawn in 3D in place of its layers while it is the wall it was drawn for
    /// ([`crate::imported`]); once it is edited, or a door in it is, it is drawn from its layers again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedShape>,
}

/// An element's shape as another program drew it: its triangles in the model's axes, mm, by the material each is in, and the key
/// ([`crate::imported::key`]) of the element it was drawn for. A wall, a floor, a roof, a ceiling and a column may carry one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedShape {
    pub key: u64,
    pub parts: Vec<ImportedPart>,
}

/// The triangles of an imported shape in one material (none: the element's own colour).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedPart {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    pub tris: Arc<Vec<[[f64; 3]; 3]>>,
}

/// The materials an element's imported shape ([`Element::imported`]) is drawn in.
fn shape_materials(e: &Element) -> impl Iterator<Item = &str> {
    e.imported().into_iter().flat_map(|s| s.parts.iter()).map(|p| p.material.as_str()).filter(|m| !m.is_empty())
}

/// The most parts an imported shape has, and the most triangles in all.
pub const MAX_IMPORTED_PARTS: usize = 64;
pub const MAX_IMPORTED_TRIANGLES: usize = 200_000;

/// A room's Limit Offset unless it says: its top 2500 mm over its own level.
pub const ROOM_LIMIT_OFFSET: f64 = 2500.0;
/// Where the level above bounds a new room: its top this far over it (under it, being negative).
pub const ROOM_BELOW_ABOVE: f64 = -300.0;
/// The side of the square an unbounded room covers round its point, mm.
pub const UNBOUNDED_ROOM: f64 = 1000.0;

/// Why a room has no boundary: no loop of walls and separation lines closes round its point, or a room placed before it
/// (this one) has the space it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unbound {
    NotEnclosed,
    Shared(Id),
}

/// The square an unbounded room covers round its point `p`, [`UNBOUNDED_ROOM`] mm a side, counter-clockwise.
pub fn unbounded_square(p: P2) -> Vec<P2> {
    let h = UNBOUNDED_ROOM / 2.0;
    let P2(x, y) = p;
    vec![P2(x - h, y - h), P2(x + h, y - h), P2(x + h, y + h), P2(x - h, y + h)]
}

/// Whether `p` lies in region `g`: inside its outer ring, in none of its islands.
pub fn region_holds(g: &Region, p: P2) -> bool {
    geom::contains(&g.outer, p) && !g.holes.iter().any(|h| geom::contains(h, p))
}

fn room_limit_offset() -> f64 {
    ROOM_LIMIT_OFFSET
}

fn is_room_limit_offset(x: &f64) -> bool {
    *x == ROOM_LIMIT_OFFSET
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn is_default<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}

fn is_zero_u32(x: &u32) -> bool {
    *x == 0
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

fn is_origin(p: &P2) -> bool {
    *p == P2(0.0, 0.0)
}

fn is_preserve(c: &Colors) -> bool {
    *c == Colors::Preserve
}

fn is_centre(l: &Location) -> bool {
    *l == Location::Centre
}

/// The line of a wall its ends lie on, as Revit's location line: its centre, its core's centre, or
/// a face, of its finish or of its core, on its exterior or its interior side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Location {
    #[default]
    #[serde(alias = "center")]
    Centre,
    #[serde(alias = "core-center")]
    CoreCentre,
    ExteriorFinish,
    InteriorFinish,
    ExteriorCore,
    InteriorCore,
}

impl Location {
    pub const ALL: [Location; 6] = [
        Location::Centre,
        Location::CoreCentre,
        Location::ExteriorFinish,
        Location::InteriorFinish,
        Location::ExteriorCore,
        Location::InteriorCore,
    ];

    /// Its name in commands and files.
    pub fn name(self) -> &'static str {
        match self {
            Location::Centre => "centre",
            Location::CoreCentre => "core-centre",
            Location::ExteriorFinish => "exterior-finish",
            Location::InteriorFinish => "interior-finish",
            Location::ExteriorCore => "exterior-core",
            Location::InteriorCore => "interior-core",
        }
    }

    /// As a menu names it.
    pub fn label(self) -> &'static str {
        match self {
            Location::Centre => ui_msg!("Wall Centreline"),
            Location::CoreCentre => ui_msg!("Core Centreline"),
            Location::ExteriorFinish => ui_msg!("Finish Face: Exterior"),
            Location::InteriorFinish => ui_msg!("Finish Face: Interior"),
            Location::ExteriorCore => ui_msg!("Core Face: Exterior"),
            Location::InteriorCore => ui_msg!("Core Face: Interior"),
        }
    }

    pub fn from_name(name: &str) -> Option<Location> {
        let n = name.trim().to_ascii_lowercase().replace("center", "centre");
        Location::ALL.into_iter().find(|l| l.name() == n)
    }
}

/// What a layer of a wall does: carries it (structure, its core), backs another (substrate),
/// insulates (thermal), seals it (a membrane, which may be as thin as nothing), or finishes a face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Function {
    #[default]
    Structure,
    Substrate,
    Thermal,
    Membrane,
    Finish,
}

impl Function {
    /// Every function, as the layer editor lists them.
    pub const ALL: [Function; 5] = [Function::Structure, Function::Substrate, Function::Thermal, Function::Membrane, Function::Finish];
}

/// A layer of a compound type: of a wall, from its exterior in; of a floor, a roof or a ceiling,
/// from its top down. Its material is one of the project's library's, or none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Its id and GUID, as an element's: given when it's made, kept while it stays where it is in its list.
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    #[serde(default)]
    pub function: Function,
    #[serde(default)]
    pub material: String,
    pub thickness: f64,
    /// A floor's or a roof's layer that takes up a shaped top's falls (IDEAS MOD-16): its `thickness` where the top is
    /// where it would be without its shape, more or less elsewhere, the layers above it following the top and those below
    /// it the level underside. One a type at most.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub variable: bool,
    /// A structure layer the type's framing members stand in ([`crate::framing::framed_layer`]), where it has several: one a
    /// type at most. None marked, the thickest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub framed: bool,
}

/// Where a layer of a type is variable: its index, and how thick the layers above it and below it are, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Variable {
    pub index: usize,
    pub above: f64,
    pub thickness: f64,
    pub below: f64,
}

impl Variable {
    /// The variable layer of `layers`, if one is.
    pub fn of(layers: &[Layer]) -> Option<Variable> {
        let index = layers.iter().position(|l| l.variable)?;
        let sum = |ls: &[Layer]| ls.iter().map(|l| l.thickness).sum::<f64>();
        Some(Variable {
            index,
            above: sum(layers.get(..index)?),
            thickness: layers.get(index)?.thickness,
            below: sum(layers.get(index + 1..)?),
        })
    }

    /// From the top down, mm, where each layer of `layers` starts and the last ends, through `depth` there: the layers
    /// above the variable one from the top, those below it from the bottom, the variable one between.
    pub fn bounds(v: Option<Variable>, layers: &[Layer], depth: f64) -> Vec<f64> {
        let total: f64 = layers.iter().map(|l| l.thickness).sum();
        let mut out = Vec::with_capacity(layers.len() + 1);
        let mut above = 0.0;
        for (k, l) in layers.iter().enumerate() {
            out.push(match v {
                Some(v) if k > v.index => depth - (total - above),
                _ if total > 0.0 && v.is_none() => depth * above / total,
                _ => above,
            });
            above += l.thickness;
        }
        out.push(depth);
        out
    }
}

/// Layers a type may have.
pub const MAX_LAYERS: usize = 32;

/// How see-through the starter library's glass is, percent.
pub const GLASS_TRANSPARENCY: u8 = 70;
/// And its water.
pub const WATER_TRANSPARENCY: u8 = 50;

/// A material of the project's library: its colour in shaded views, the patterns its cut shows in plans and sections, and the
/// ones its surfaces show where a plan looks down on a floor or a ceiling plan up at a ceiling: each a foreground over a
/// background, as Revit's. Its parameters are in [`crate::materials`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub color: [u8; 3],
    #[serde(default)]
    pub cut: Pattern,
    #[serde(default)]
    pub surface: Pattern,
    /// The project's fill patterns its cut and its surfaces show, by name, as Revit's materials: over `cut` and `surface`
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_pattern: Option<String>,
    /// The colours its cut's and its surfaces' foreground patterns are drawn in; none, the drawing's own ink.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_color: Option<[u8; 3]>,
    /// What its cut and its surfaces show behind their foreground patterns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_background: Option<PatternLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_background: Option<PatternLayer>,
    /// A picture its cut and its surfaces show in plans and sections in place of their patterns, foreground and background: a tile
    /// of it its size in the building, turned and moved as a texture is (of kind `image`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_image: Option<Texture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_image: Option<Texture>,
    /// What its surfaces look like in the 3D view, over its colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<Texture>,
    /// How much of what lies behind its surfaces shows through them in the 3D view, percent: 0 (opaque) to 100.
    #[serde(default, skip_serializing_if = "is_clear")]
    pub transparency: u8,
    /// Its density, kg/m³, which a material takeoff weighs it by; 0, not known (and no mass).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub density: f64,
    /// For a sheet (a membrane, a housewrap), its mass per square metre, kg/m², which a takeoff weighs it by;
    /// 0, not a sheet given so, and its `density` weighs it by its volume.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mass_per_m2: f64,
    /// Its values of the parameters every material has and of the project parameters for materials, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, serde_json::Value>,
}

/// A pattern behind a material's foreground: one drawn in code, or one of the project's fill patterns (`fill`, over it), in a
/// colour of its own (none, the drawing's ink).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternLayer {
    #[serde(default)]
    pub pattern: Pattern,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

fn is_clear(x: &u8) -> bool {
    *x == 0
}

impl Default for Material {
    fn default() -> Material {
        Material {
            color: [200, 200, 200],
            cut: Pattern::None,
            surface: Pattern::None,
            cut_pattern: None,
            surface_pattern: None,
            cut_color: None,
            surface_color: None,
            cut_background: None,
            surface_background: None,
            cut_image: None,
            surface_image: None,
            texture: None,
            transparency: 0,
            density: 0.0,
            mass_per_m2: 0.0,
            parameters: BTreeMap::new(),
        }
    }
}

/// A drafting pattern, drawn in code: its lines a few pixels apart whatever the scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    #[default]
    None,
    Solid,
    Diagonal,
    Crosshatch,
    Horizontal,
    Vertical,
    Grid,
    Brick,
    Concrete,
    Insulation,
}

impl Pattern {
    pub const ALL: [Pattern; 10] = [
        Pattern::None,
        Pattern::Solid,
        Pattern::Diagonal,
        Pattern::Crosshatch,
        Pattern::Horizontal,
        Pattern::Vertical,
        Pattern::Grid,
        Pattern::Brick,
        Pattern::Concrete,
        Pattern::Insulation,
    ];
}

/// A slab under its top, along `boundary` (counter-clockwise), open through its `openings` (holes
/// inside it, apart): its top at its level, `offset` mm above it; with a slope arrow, from tail to
/// head in plan, the top there and rising `slope` degrees toward the head (falling, negative). It's
/// its type's thickness across its slope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    pub boundary: Vec<P2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<Vec<P2>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slope: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrow: Option<[P2; 2]>,
    /// Carries load: a structural floor, as Revit's Floor: Structural makes one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub structural: bool,
    /// Where its top's model pattern starts, and how far it's turned, degrees: Revit's aligned and rotated pattern.
    #[serde(default, skip_serializing_if = "crate::fills::at_origin")]
    pub pattern_origin: P2,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pattern_angle: f64,
    /// The sketch it was drawn or last edited by: its lines, each a part with an id and a GUID of its own. Empty when it
    /// was made another way (over the walls, from a file); Edit Boundary then starts from its outline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<crate::sketch::SketchLine>,
    /// Points and split lines on its top, which fold it into planes (falls to a drain, a ridge, a valley); none, it's flat
    /// or one slope.
    #[serde(default, skip_serializing_if = "Shape::is_empty")]
    pub shape: Shape,
    /// Its framing type (`types.framing`), whose joists, rims, trimmers and blocking are worked out from it
    /// ([`crate::framing::floor`]); none, it isn't framed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<String>,
    /// The way its joists run, degrees from +x; none, square to its outline's longest edge (spanning the short way).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing_angle: Option<f64>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// The shape another program drew it in ([`ImportedShape`]: a Revit element's own geometry), drawn in 3D in place of its own
    /// while it is the element it was drawn for; once it is edited, it is drawn from its own geometry again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedShape>,
}

/// A floor's top folded into planes: points raised or lowered on it, and split lines it folds along. Between them it's
/// triangles (`triangulation::constrained`), its outline's and its openings' corners at their height unless a point is
/// there, and neighbours in one plane are one piece (`Model::floor_faces`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<ShapePoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<SplitLine>,
}

impl Shape {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.lines.is_empty()
    }

    /// The nearest of its points within `reach` of `q`, where a grip takes hold of one.
    pub fn point_near(&self, q: P2, reach: f64) -> Option<P2> {
        self.points.iter().map(|p| p.at).filter(|p| p.dist(q) <= reach).min_by(|a, b| a.dist(q).total_cmp(&b.dist(q)))
    }

    /// It with its point at `from` dragged to `to`, at the same height, the split lines ending there going with it; the
    /// same shape when no point is at `from`.
    pub fn moved(&self, from: P2, to: P2) -> Shape {
        let mut s = self.clone();
        if !s.points.iter().any(|p| p.at.dist(from) <= TOL) {
            return s;
        }
        let near = |q: P2| q.dist(from) <= TOL;
        for p in s.points.iter_mut().filter(|p| near(p.at)) {
            p.at = to;
        }
        for l in &mut s.lines {
            for end in [&mut l.a, &mut l.b] {
                if near(*end) {
                    *end = to;
                }
            }
        }
        s
    }

    /// It with its point at `at` given height `z`, or with a corner there, a new point at that height.
    pub fn raised(&self, at: P2, z: f64) -> Shape {
        let mut s = self.clone();
        match s.points.iter_mut().find(|p| p.at.dist(at) <= TOL) {
            Some(p) => p.z = z,
            None => s.points.push(ShapePoint { at, z, ..Default::default() }),
        }
        s
    }
}

impl Floor {
    /// What of its shape lies within `reach` of `q`, as Modify Sub Elements picks it: the nearest of its shape's points and
    /// its outline's and openings' corners; else both ends of the nearest edge, a split line's, the outline's or an
    /// opening's; else nothing.
    pub fn shape_pick(&self, q: P2, reach: f64) -> Vec<P2> {
        let rings = || std::iter::once(&self.boundary).chain(&self.openings);
        let corners = self.shape.points.iter().map(|p| p.at).chain(rings().flatten().copied());
        if let Some(c) = corners.filter(|c| c.dist(q) <= reach).min_by(|a, b| a.dist(q).total_cmp(&b.dist(q))) {
            return vec![c];
        }
        let edges = self.shape.lines.iter().map(|l| (l.a, l.b)).chain(rings().flat_map(|r| geom::ring_edges(r)));
        let off = |(a, b): &(P2, P2)| geom::dist_to_segment(q, *a, *b);
        edges.filter(|e| off(e) <= reach).min_by(|x, y| off(x).total_cmp(&off(y))).map_or_else(Vec::new, |(a, b)| vec![a, b])
    }
}

/// A point on a floor's top, `z` mm above (negative, below) where the top would be without its shape. A part, with an id
/// and a GUID of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapePoint {
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    pub at: P2,
    pub z: f64,
}

/// A line a floor's top folds along, from `a` to `b`, each end one of its shape's points or a corner of its outline or an
/// opening. A part, with an id and a GUID of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitLine {
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    pub a: P2,
    pub b: P2,
}

/// A closed solid: its corners, and each face as loops of indices into them, its outline first and then its holes,
/// counter-clockwise seen from outside.
pub type Polyhedron = (Vec<[f64; 3]>, Vec<Vec<Vec<usize>>>);

/// How much a closed solid holds, mm³: by the divergence theorem, each face's loops fanned into triangles, each with the
/// origin a tetrahedron, signed by the way it turns.
pub fn volume((corners, faces): &Polyhedron) -> f64 {
    let at = |i: &usize| corners.get(*i).copied().unwrap_or_default();
    let det = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| {
        a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
    };
    let six: f64 = faces
        .iter()
        .flatten()
        .filter_map(|l| {
            let first = at(l.first()?);
            Some(l.windows(2).skip(1).map(|w| det(first, at(&w[0]), at(&w[1]))).sum::<f64>())
        })
        .sum();
    six / 6.0
}

/// A planar element's areas, mm²: what its surface measures and what its openings take from it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Areas {
    pub net: f64,
    pub openings: f64,
}

/// What a planar element measures, mm² and mm³: its [`Areas`], its plan projection (`plan`, a
/// floor's or a roof's) and its net volume.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quantities {
    pub areas: Areas,
    pub plan: Option<f64>,
    pub volume: f64,
}

/// A shaped floor's top triangulated: the triangles, each corner lifted to its height, and each triangle's plane.
type ShapeMesh = (crate::triangulation::Triangulation, Vec<[f64; 3]>, Vec<walls::Plane>);

/// The most points a shape has, and the most split lines.
pub const MAX_SHAPE_POINTS: usize = 2_000;
pub const MAX_SPLIT_LINES: usize = 2_000;
/// The least mm between a toposolid's contour lines, the most levels its contours cut, and the most segments they have.
pub const MIN_CONTOUR_INTERVAL: f64 = 10.0;
pub const MAX_CONTOURS: usize = 1_000;
pub const MAX_CONTOUR_SEGMENTS: usize = 20_000;

/// A ceiling along `boundary` (counter-clockwise), open through its `openings` (holes inside it,
/// apart), its underside `offset` mm above its level, its type's thickness over that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ceiling {
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    pub boundary: Vec<P2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<Vec<P2>>,
    pub offset: f64,
    /// The sketch it was drawn or last edited by: its lines, each a part with an id and a GUID of its own. Empty when it
    /// was made another way (over the walls, from a file); Edit Boundary then starts from its outline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<crate::sketch::SketchLine>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// The shape another program drew it in ([`ImportedShape`]: a Revit element's own geometry), drawn in 3D in place of its own
    /// while it is the element it was drawn for; once it is edited, it is drawn from its own geometry again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedShape>,
}

/// A shaft opening: a hole along `boundary` through the floors, ceilings and roofs it passes
/// through, from `base_offset` above `level` up to `top_level`, or `height` mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shaft {
    pub level: Guid,
    pub boundary: Vec<P2>,
    /// Holes in the shaft, as a floor's openings: the slabs are not cut there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<Vec<P2>>,
    #[serde(default)]
    pub top_level: Option<Guid>,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub base_offset: f64,
    /// The sketch it was drawn or last edited by: its lines, each a part with an id and a GUID of its own. Empty when it
    /// was made another way (over the walls, from a file); Edit Boundary then starts from its outline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<crate::sketch::SketchLine>,
}

/// A mass, Revit's conceptual building volume: `boundary` (counter-clockwise) extruded from `base_offset` above `level`
/// up to `top_level`, or `height` mm. Walls, floors and roofs are made from its faces; its floors, one for each level it
/// crosses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mass {
    #[serde(default)]
    pub name: String,
    pub level: Guid,
    pub boundary: Vec<P2>,
    #[serde(default)]
    pub top_level: Option<Guid>,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub base_offset: f64,
    /// Its outline at the top, point for point with `boundary` at the base: the mass is lofted straight between the two. A
    /// sloped mass is one whose top outline is its footprint moved sideways. None: it stands straight up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Vec<P2>>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

impl Mass {
    /// Whether its top outline is not its footprint: it is lofted between the two.
    pub fn lofted(&self) -> bool {
        self.top.as_ref().is_some_and(|t| *t != self.boundary)
    }

    /// Its top outline, counter-clockwise like [`Mass::footprint`] and point for point with it: the footprint itself when it
    /// stands straight up.
    pub fn top_ring(&self) -> Vec<P2> {
        let mut ring = self.top.as_ref().filter(|t| t.len() == self.boundary.len()).unwrap_or(&self.boundary).clone();
        if geom::area(&self.boundary) < 0.0 {
            ring.reverse();
        }
        ring
    }

    /// Where its top face is: a level, and how far over it.
    pub fn top_face(&self) -> (Guid, f64) {
        self.top_level.map_or((self.level, self.base_offset + self.height), |t| (t, 0.0))
    }

    /// Its footprint, counter-clockwise whichever way round `boundary` was given.
    pub fn footprint(&self) -> Vec<P2> {
        let mut ring = self.boundary.clone();
        if geom::area(&ring) < 0.0 {
            ring.reverse();
        }
        ring
    }
}

/// A door or window in a host wall, centred `offset` mm along it from the wall's start. Of a `family`
/// (a door's or a window's own, its `type` one of that family's) or, with none, of one of the project's
/// door or window types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    pub host: Guid,
    pub offset: f64,
    /// Height of its bottom above the wall's base (0 for doors).
    #[serde(default)]
    pub sill: f64,
    #[serde(default)]
    pub mark: String,
    /// Swing (doors) or face (windows) to the wall's other side.
    #[serde(default)]
    pub flip_facing: bool,
    /// Hinge on the other jamb.
    #[serde(default)]
    pub flip_hand: bool,
    /// Revit's Orientation in a slanted wall: Slanted, leaning with the wall; else Vertical (the default), standing upright where
    /// the wall has leant to halfway up it. The wall is cut the same either way. Nothing changes in an upright wall.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slanted: bool,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    /// Its room type, which says whether it has a floor and a ceiling of its own, of what types and how far from its level.
    #[serde(rename = "type", default = "room_type")]
    pub type_name: String,
    pub level: Guid,
    /// A point inside the room. The boundary is found from the walls around it, so it follows
    /// them when they move.
    pub point: P2,
    pub name: String,
    pub number: String,
    /// What a file from before format 20 holds, a colour of the room's own on plans: `Model::migrate` moves it to a room
    /// type (`RoomType::colour`), so a room of the project has none, and `Model::check` refuses one.
    #[serde(default, skip_serializing)]
    pub colour: Option<[u8; 3]>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// Revit's Base Offset: its bottom, this far above its level (mm).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub base_offset: f64,
    /// Revit's Upper Limit: the level its top is measured from; none, its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_level: Option<Guid>,
    /// Revit's Limit Offset: its top, this far above its upper limit (mm).
    #[serde(default = "room_limit_offset", skip_serializing_if = "is_room_limit_offset")]
    pub limit_offset: f64,
    /// Frozen, it keeps the boundary it had when frozen (`kept`) and the walls are never searched for it again: it keeps its
    /// size whatever the walls do, and a project of many rooms is drawn and scheduled without finding each one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frozen: bool,
    /// What a frozen room keeps, given it after the command that froze it (`Model::keep_rooms`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,
    /// The floor made for it, as its type says, which follows its boundary at the walls' faces (`Model::follow_rooms`).
    #[serde(default, skip_serializing_if = "Finish::is_none")]
    pub floor: Finish,
    /// The ceiling made for it, likewise.
    #[serde(default, skip_serializing_if = "Finish::is_none")]
    pub ceiling: Finish,
}

/// The floor or the ceiling a room's type asks for: none made yet (or none asked for), the one that follows the room, or
/// let go (Disconnect), which stays so until it is made again (Regenerate).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Finish {
    #[default]
    None,
    Connected(Guid),
    Disconnected,
}

impl Finish {
    pub fn is_none(&self) -> bool {
        *self == Finish::None
    }

    /// The element that follows the room, while one does.
    pub fn connected(&self) -> Option<Guid> {
        match self {
            Finish::Connected(g) => Some(*g),
            _ => None,
        }
    }
}

/// Which of a room's finishes: its floor or its ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Floor,
    Ceiling,
}

impl Part {
    pub const BOTH: [Part; 2] = [Part::Floor, Part::Ceiling];

    pub fn name(self) -> &'static str {
        match self {
            Part::Floor => "floor",
            Part::Ceiling => "ceiling",
        }
    }
}

/// The room type a new project has, and the one a room read from a file without one is of: no floor, no ceiling.
pub const ROOM_TYPE: &str = "Standard";

fn room_type() -> String {
    ROOM_TYPE.into()
}

impl Room {
    /// A room at `point` on `level`, its height Revit's unless it says (up to [`ROOM_LIMIT_OFFSET`] over its level), not
    /// frozen.
    pub fn new(level: Guid, point: P2, name: impl Into<String>, number: impl Into<String>) -> Room {
        Room {
            type_name: ROOM_TYPE.into(),
            level,
            point,
            name: name.into(),
            number: number.into(),
            colour: None,
            params: BTreeMap::new(),
            base_offset: 0.0,
            top_level: None,
            limit_offset: ROOM_LIMIT_OFFSET,
            frozen: false,
            kept: None,
            floor: Finish::None,
            ceiling: Finish::None,
        }
    }

    /// Its floor or its ceiling.
    pub fn finish(&self, part: Part) -> Finish {
        match part {
            Part::Floor => self.floor,
            Part::Ceiling => self.ceiling,
        }
    }

    pub fn finish_mut(&mut self, part: Part) -> &mut Finish {
        match part {
            Part::Floor => &mut self.floor,
            Part::Ceiling => &mut self.ceiling,
        }
    }
}

/// A frozen room's boundary, measured both ways the project may measure rooms (`room_area`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<Region>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<Region>,
}

impl Kept {
    pub fn at(&self, at: RoomArea) -> Option<&Region> {
        match at {
            RoomArea::Centre => self.centre.as_ref(),
            RoomArea::Finish => self.finish.as_ref(),
        }
    }

    /// Each of its rings moved by `f`; a mirror image turned back counter-clockwise, its holes clockwise.
    pub fn map(&mut self, f: impl Fn(P2) -> P2) {
        for g in self.centre.iter_mut().chain(self.finish.iter_mut()) {
            g.outer.iter_mut().for_each(|q| *q = f(*q));
            if geom::area(&g.outer) < 0.0 {
                g.outer.reverse();
            }
            for h in &mut g.holes {
                h.iter_mut().for_each(|q| *q = f(*q));
                if geom::area(h) > 0.0 {
                    h.reverse();
                }
            }
        }
    }
}

/// Which of an element's lines a dimension measures to: a wall's centre line, its face on the
/// left or the right of its start-to-end direction, or its start or end; a column's centre line
/// along its angle, the line across it, its faces or its end caps; a door's or a window's centre,
/// or its jamb toward its wall's start or end. A grid has only its line. A component has its family's reference planes: its
/// centre lines, along and across it, and the others by GUID.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    #[default]
    #[serde(alias = "center")]
    Centre,
    /// A column's centre line square to its angle: the one across it. New in file format 18.
    Across,
    Left,
    Right,
    Start,
    End,
    /// A stair's edge seen in plan, by its place in [`crate::stairs::reference_edges`]: a run's side or end, a riser, a
    /// landing's edge.
    Edge(u32),
    /// A component's reference plane, by its GUID in the component's family: one that stands upright and is a reference
    /// ([`Model::component_reference_lines`]). Its datums are its `Centre` (Center (Front/Back)) and `Across` (Center
    /// (Left/Right)), as a column's centre lines are. New in file format 21.
    Plane(Guid),
    /// The top and the bottom of what a section or an elevation sees edge on: a floor's or a ceiling's faces, a wall's top
    /// and base, a door's or a window's head and sill, a column's top and base. Only a section's or an elevation's
    /// dimension measures to them ([`crate::drawing_plane::reference`]). New in file format 21.
    Top,
    Bottom,
}

impl Face {
    /// The same line of a mirrored wall, which runs back the other way: its start and end swap
    /// (a door's or a window's jambs too), its exterior and interior faces stay its left and right.
    pub fn mirrored(self) -> Face {
        match self {
            Face::Start => Face::End,
            Face::End => Face::Start,
            other => other,
        }
    }

    /// The same line of a flipped wall, which runs the other way about the same line: its left and
    /// right swap, and its start and end.
    pub fn flipped(self) -> Face {
        match self {
            Face::Left => Face::Right,
            Face::Right => Face::Left,
            other => other.mirrored(),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Face::Centre => "centre line",
            Face::Across => "across line",
            Face::Left => "left face",
            Face::Right => "right face",
            Face::Start => "start",
            Face::End => "end",
            Face::Edge(_) => "edge",
            Face::Plane(_) => "reference plane",
            Face::Top => "top",
            Face::Bottom => "bottom",
        }
    }
}

/// A line a dimension measures to, or with `point`, the point at one end of it: a wall's centre line's end, a face's
/// corner, a detail line's or a grid's end, a jamb's end at either face of its wall. With `link`, an element of a linked
/// model's: `id` is its GUID in the linked file, which never changes, and `link` the link, this project's element; it is
/// measured in the link's model and placed as the link stands ([`Model::link_map`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub id: Guid,
    #[serde(default)]
    pub face: Face,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<End>,
    /// The link whose model `id` is an element of. New in file format 21.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Guid>,
}

impl Reference {
    /// Element `id`'s line `face`.
    pub fn line(id: Guid, face: Face) -> Reference {
        Reference { id, face, point: None, link: None }
    }

    /// The same reference, as the linked model it names an element of sees it: without its `link`.
    pub fn own(self) -> Reference {
        Reference { link: None, ..self }
    }

    /// The element of this project it points at: its own, or for a linked model's, its link.
    pub fn target(&self) -> Guid {
        self.link.unwrap_or(self.id)
    }

    /// The same of a mirrored element, which runs back the other way ([`Face::mirrored`]): the end of a line along it
    /// swaps, and a line across it (a wall's end, any of an `opening`'s lines) still runs from its inside to its outside.
    pub fn mirrored(self, opening: bool) -> Reference {
        let along = !opening && matches!(self.face, Face::Centre | Face::Left | Face::Right);
        Reference { face: self.face.mirrored(), point: self.point.map(|p| if along { p.other() } else { p }), ..self }
    }

    /// The same of a mirrored column, which Mirror turns by its reflection (its angle's direction reflected, not run back
    /// the other way as a wall's is): its left and right faces swap, and the end of a line across it (`across`, a cap) swaps.
    pub fn mirrored_column(self) -> Reference {
        let face = match self.face {
            Face::Left => Face::Right,
            Face::Right => Face::Left,
            other => other,
        };
        let across = matches!(self.face, Face::Across | Face::Start | Face::End);
        Reference { face, point: self.point.map(|p| if across { p.other() } else { p }), ..self }
    }
}

/// Which end of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Start,
    End,
}

impl End {
    pub fn other(self) -> End {
        match self {
            End::Start => End::End,
            End::End => End::Start,
        }
    }
}

/// How far a point, `from`, stands from a line `toward` it (a unit vector): see [`Model::clearances`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearance {
    pub from: P2,
    pub toward: P2,
    pub distance: f64,
    pub to: Reference,
}

/// The nearest of `lines` from `at` going `toward` (a unit vector), as far as each runs; a line `at` stands on is no
/// distance away, so the next one counts.
fn nearest(lines: &[(Reference, Line)], at: P2, toward: P2) -> Option<Clearance> {
    lines
        .iter()
        .filter_map(|&(to, (a, b))| {
            let hit = geom::line_intersection(at, at + toward, a, b)?;
            let distance = (hit - at).dot(toward);
            (distance > TOL && geom::dist_to_segment(hit, a, b) <= 1e-6).then_some(Clearance { from: at, toward, distance, to })
        })
        .min_by(|x, y| x.distance.total_cmp(&y.distance))
}

/// A dimension in a level's plan. Aligned: the distances between parallel references, along a
/// line through `at` across them; between points, along the line through the first two; lines and points, square to the
/// lines. Linear: the same, its line horizontal or vertical as `orient` says (its lines square to it). Angular: the angle between two references that meet, on the
/// side of `at`, its arc through `at`. Radial: a round element's radius, its line toward `at`; diameter, across it through
/// its centre. Arc length: how long an arc is along it, its line an arc through `at` round the same centre. It
/// measures the model as it is, so it follows what it measures.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub level: Guid,
    /// The plan view of `level` it is in, when not the level's own plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<Guid>,
    /// In its plan's reflected ceiling plan rather than its floor plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ceiling: bool,
    #[serde(default)]
    pub kind: DimKind,
    /// A linear dimension's: which way its line runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orient: Option<Orient>,
    pub refs: Vec<Reference>,
    pub at: P2,
    /// Its dimension type (`crate::dims`): how it draws and letters its numbers.
    #[serde(rename = "type", default)]
    pub type_name: String,
    /// Before and after each number, as Revit's Prefix and Suffix.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    /// Over and under its numbers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub above: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub below: String,
    /// What shows instead of each number, as Revit's Replace With Text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub replace: String,
    /// Its segments show its type's equality text (EQ) instead of their lengths.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equality: bool,
    /// Text of single segments' own, over the dimension's (Revit's Dimension Text on one segment).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<SegmentText>,
    /// Its segments are kept equal: what it measures to between its first and last moves to keep them so (`crate::constraints`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equal: bool,
    /// Its segments locked at a length: what it measures to moves together to keep them so.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<Lock>,
    /// The lock Align left: two references kept on one line (its one segment locked at 0), drawn on screen as a padlock where
    /// they meet and never on paper.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alignment: bool,
}

/// A dimension in a 3D view, as Revit's aligned dimension there: the distance between two points of the model, or square
/// from one to an edge (between two parallel edges, how far apart they are), its line through `at` (what it measures moved
/// square off it), drawn in `view` and on a sheet that holds the view (`crate::dims3d`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension3D {
    /// The 3D view that holds it.
    pub view: Guid,
    pub refs: [Ref3; 2],
    /// A point its line passes through, [x, y, z] mm.
    pub at: [f64; 3],
    /// Its dimension type (`crate::dims`), as a plan's dimensions have: how it draws and letters its number.
    #[serde(rename = "type", default)]
    pub type_name: String,
}

/// What a dimension in a 3D view measures to: a point of the model, [x, y, z] mm; on an edge, the edge's two ends too, which
/// it measures square to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref3 {
    pub at: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<[[f64; 3]; 2]>,
}

/// A dimension's segment `segment` (counted as its values are) kept at `length` mm, Revit's padlock.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub segment: usize,
    pub length: f64,
}

/// One segment's own text: what it shows in place of the dimension's where it says something. `segment` counts its numbers
/// as [`Model::dimension_labels`] gives them, from 0: west to east, or south to north.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentText {
    pub segment: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub above: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub below: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub replace: String,
}

impl SegmentText {
    /// Its texts by name, as the dimension's are.
    pub fn fields(&self) -> [(&'static str, &String); 5] {
        [("prefix", &self.prefix), ("suffix", &self.suffix), ("above", &self.above), ("below", &self.below), ("replace", &self.replace)]
    }

    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|(_, t)| t.is_empty())
    }
}

impl Dimension {
    /// Segment `i`'s text `field` (prefix, suffix, above, below or replace): its own, else the dimension's.
    pub fn text(&self, i: usize, field: &str) -> &str {
        let own =
            self.texts.iter().find(|t| t.segment == i).and_then(|t| t.fields().into_iter().find(|(n, _)| *n == field)).map(|(_, t)| t);
        let whole = match field {
            "prefix" => &self.prefix,
            "suffix" => &self.suffix,
            "above" => &self.above,
            "below" => &self.below,
            _ => &self.replace,
        };
        own.filter(|t| !t.is_empty()).unwrap_or(whole)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DimKind {
    #[default]
    Aligned,
    Linear,
    Angular,
    Radial,
    /// Across a round element, through its centre.
    Diameter,
    /// Along an arc: a curved wall's centre line or face, or a detail line's arc.
    ArcLength,
}

/// Which way a linear dimension's line runs: horizontal, measuring east and west, or vertical, north and south.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orient {
    Horizontal,
    Vertical,
}

impl Orient {
    /// The way it measures.
    pub fn along(self) -> P2 {
        match self {
            Orient::Horizontal => P2(1.0, 0.0),
            Orient::Vertical => P2(0.0, 1.0),
        }
    }

    /// How a dimension between `points` placed at `at` runs, as Archicad's and AutoCAD's do: past the points' east or
    /// west, vertical; past their north or south, horizontal; among them, aligned (None). Where they span no width, it
    /// can't be horizontal, nor vertical where they span no height.
    pub fn follow(points: &[P2], at: P2) -> Option<Orient> {
        let (lo, hi) = points.iter().fold((P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), p| {
            (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))
        });
        let (wide, tall) = (hi.0 - lo.0 > TOL, hi.1 - lo.1 > TOL);
        let (beside, over) = (at.0 < lo.0 || at.0 > hi.0, at.1 < lo.1 || at.1 > hi.1);
        match (wide, tall) {
            (true, false) => Some(Orient::Horizontal),
            (false, true) => Some(Orient::Vertical),
            _ if beside && !over => Some(Orient::Vertical),
            _ if over && !beside => Some(Orient::Horizontal),
            // Off a corner: the way it is farther out.
            _ if beside && over => {
                let dx = (lo.0 - at.0).max(at.0 - hi.0);
                let dy = (lo.1 - at.1).max(at.1 - hi.1);
                Some(if dx > dy { Orient::Vertical } else { Orient::Horizontal })
            }
            _ => None,
        }
    }
}

/// A text note in a view: a level's plan, a section, an elevation or a sheet. `at` is the top left
/// of its first line, in the view's own terms; lettered as its text type says (`crate::text`); turned
/// `angle` degrees counter-clockwise; with a leader to `leader`, straight, in two segments or curved as
/// `leader_kind` says. With `override_format`, its `runs`
/// make parts of it bold, italic or underlined, or not, whatever its type says; they stay when its type
/// changes. `size` is a note's from before text types, which a file's reading gives a type of that size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub view: Guid,
    /// In its plan's reflected ceiling plan rather than its floor plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ceiling: bool,
    pub at: P2,
    pub text: String,
    #[serde(rename = "type", default)]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default)]
    pub angle: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader: Option<P2>,
    #[serde(default, skip_serializing_if = "LeaderKind::is_straight")]
    pub leader_kind: LeaderKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub override_format: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<crate::text::Run>,
}

/// An annotation family placed in a view: its type's symbols, in the family's millimetres, with the instance's values.
/// `view` is a sheet or a flat view (a plan, a ceiling plan, a section, an elevation or a detail view); `at` is in that
/// view's own terms: paper mm on a sheet, plan mm in a plan, along and up in a section or an elevation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    pub view: Guid,
    pub family: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub at: P2,
    #[serde(default)]
    pub angle: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

/// How a note's leader reaches the point it names: straight from the note's side, in two segments (a shoulder level
/// with the note, its lettering's height long, then to the point), or as an arc bowing from that shoulder's corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderKind {
    #[default]
    Straight,
    TwoSegment,
    Curved,
}

impl LeaderKind {
    /// Its name in a command or a file.
    pub fn name(self) -> &'static str {
        match self {
            LeaderKind::Straight => "straight",
            LeaderKind::TwoSegment => "two_segment",
            LeaderKind::Curved => "curved",
        }
    }

    /// Whether it is left out of a file: straight, the default.
    fn is_straight(&self) -> bool {
        *self == LeaderKind::Straight
    }
}

/// A scan placed: the project's `cloud`, its middle at `at` in plan and `offset` mm over `level`, turned `angle` degrees
/// (counter-clockwise) about its middle. It holds no `params`: phases and paint don't reach it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointCloud {
    pub cloud: String,
    pub level: Guid,
    pub at: P2,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub angle: f64,
}

/// A CAD drawing placed, Revit's import: the project's `cad`, its point `origin` (in its own units) on `at` on `level`, each of
/// its units `scale` mm, turned `angle` degrees (counter-clockwise) about `at`. With a `view`, only that plan shows it (Revit's
/// Current view only); without, every plan of its level does. `hidden` are layers it doesn't show in any view, and `colors`
/// says how it draws its colours. It holds no `params`: phases and paint don't reach it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CadImport {
    pub cad: String,
    pub level: Guid,
    pub at: P2,
    #[serde(default, skip_serializing_if = "is_origin")]
    pub origin: P2,
    pub scale: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<Guid>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "is_preserve")]
    pub colors: Colors,
}

/// A picture placed in a plan, as Revit's Insert > Image (and Link Image, with `path`), or a PDF's page as one, as Revit's
/// Insert > PDF: the project's `picture` (one of
/// `Model::images`) with its middle on `at` on `level`, `width` mm across and as tall as its pixels say. With a `view`, only
/// that plan shows it; without, every plan of its level does. It is drawn under the model, as a CAD import is. Linked, it
/// keeps the file it came from, which `reload_image` reads again; the project holds the picture, so it opens without it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacedImage {
    pub picture: String,
    pub level: Guid,
    pub at: P2,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<Guid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The page of the PDF it is, from 1, when it's one: `reload_image` draws that page again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Drawn over the model rather than under it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub front: bool,
    /// Mirrored left to right, and top to bottom: what `mirror` about an upright or a level line makes of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip_x: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip_y: bool,
    /// A PDF's page snapped to: its lines' and shapes' edges, their ends and middles, as a CAD import's (`snap.rs`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snaps: bool,
}

/// The widest an image placed may be, mm: 10 km.
pub const MAX_IMAGE_WIDTH: f64 = 1e7;

impl PlacedImage {
    /// Its PDF page's size on paper, mm, when it is one the project holds as a drawing.
    pub fn paper(&self, m: &Model) -> Option<[f64; 2]> {
        let d = m.pdfs.get(&self.picture)?.drawing();
        Some([d.size[0] * 25.4 / 72.0, d.size[1] * 25.4 / 72.0])
    }

    /// How tall it stands, mm: its width over its paper's aspect when it's a PDF's page (exact, so a drawing to scale lies
    /// true), else its picture's; none where the project doesn't hold its picture.
    pub fn height(&self, m: &Model) -> Option<f64> {
        let (w, h) = m.images.get(&self.picture)?.size();
        if let Some([pw, ph]) = m.pdfs.get(&self.picture).map(|d| d.drawing().size)
            && pw > 0.0
            && ph > 0.0
        {
            return Some(self.width * ph / pw);
        }
        (w > 0).then(|| self.width * h as f64 / w as f64)
    }

    /// Its corners, lower left and upper right, in plan.
    pub fn bounds(&self, m: &Model) -> Option<[P2; 2]> {
        let h = self.height(m)?;
        Some([P2(self.at.0 - self.width / 2.0, self.at.1 - h / 2.0), P2(self.at.0 + self.width / 2.0, self.at.1 + h / 2.0)])
    }
}

/// Where a placed drawing's point `p`, in its own units, is in plan, mm.
pub fn cad_place(ci: &CadImport) -> impl Fn(P2) -> P2 + use<> {
    let (sin, cos) = ci.angle.to_radians().sin_cos();
    let (at, origin, k) = (ci.at, ci.origin, ci.scale);
    move |p: P2| {
        let (x, y) = ((p.0 - origin.0) * k, (p.1 - origin.1) * k);
        P2(at.0 + x * cos - y * sin, at.1 + x * sin + y * cos)
    }
}

/// The point of a placed drawing, in its own units, at `q` in plan: [`cad_place`] undone.
pub fn cad_unplace(ci: &CadImport, q: P2) -> P2 {
    let (sin, cos) = ci.angle.to_radians().sin_cos();
    let (x, y) = (q.0 - ci.at.0, q.1 - ci.at.1);
    P2(ci.origin.0 + (x * cos + y * sin) / ci.scale, ci.origin.1 + (-x * sin + y * cos) / ci.scale)
}

/// The most layers an import may hide, and a drawing's mm to its unit at most and at least.
pub const MAX_HIDDEN: usize = 10_000;
pub const CAD_SCALE: std::ops::RangeInclusive<f64> = 1e-6..=1e7;

/// A spot elevation in a view: in a level's plan, the height of the top of `host` at `at`; in a
/// section or an elevation, of its point `at`, along and up. With `slope`, a spot slope: in a plan, how steeply the top of
/// `host` (a floor or a roof) falls at `at`, and which way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    pub view: Guid,
    /// In its plan's reflected ceiling plan rather than its floor plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ceiling: bool,
    pub at: P2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Guid>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slope: bool,
    /// A spot coordinate: in a plan, the north and east of `at`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub coordinate: bool,
    /// What it measures from: the Project Base Point or the Survey Point. A spot coordinate's type says, and this picks the
    /// type one from before types takes.
    #[serde(default, skip_serializing_if = "crate::coordinates::Origin::is_default")]
    pub origin: crate::coordinates::Origin,
    /// Its type: a spot coordinate's (`spots`) when `coordinate`, else a spot elevation's (`elevation_types`).
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// A spot coordinate's leader, from its point to `end`, and the shoulder its text stands on.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub leader: bool,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub shoulder: bool,
    /// Where its leader ends: else up and to the right of the point, 8 mm on paper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<P2>,
}

impl Spot {
    /// A spot elevation in `view` at `at`, as a command makes one before it says more.
    pub fn new(view: Guid, at: P2) -> Spot {
        Spot {
            view,
            ceiling: false,
            at,
            host: None,
            slope: false,
            coordinate: false,
            origin: Default::default(),
            type_name: None,
            leader: true,
            shoulder: true,
            end: None,
        }
    }
}

/// A north arrow anchored in a plan. Its direction comes from the active project location.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NorthArrow {
    pub view: Guid,
    pub at: P2,
}

/// Another project shown in this one, a reference that can't be edited: Revit's linked model. The file stays where it is;
/// what it holds is read when the link is made, and again by `reload`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub name: String,
    /// The `.bimc` (or earlier `.bimcraft`) or `.ifc` it reads, as it was given: a relative one is relative to this project's file.
    pub path: String,
    /// Where its origin stands in this project, and how far it is turned about it, degrees. Its levels stand at their own
    /// elevations. By base points or shared coordinates, both are worked out each time it is drawn (`link::placement`).
    pub at: P2,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    /// How it is placed: by hand (`at`, `angle`), base point on base point, or by shared coordinates.
    #[serde(default, skip_serializing_if = "crate::link::By::is_default")]
    pub by: crate::link::By,
    /// By shared coordinates, which of its locations it stands at: its active one where none is named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// By hand, how far it is raised, mm: where Reset Coordinates pinned one that stood higher by its coordinates.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub raised: f64,
    /// By base points or shared coordinates, where it stood when last worked out with its file loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<Placed>,
    /// Unloaded, as Manage Links unloads it: it stays where it stands and draws nothing, and opening the project doesn't
    /// read its file. `reload` loads it again. An older version leaves it out of a file and loads the link.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unloaded: bool,
}

/// Where a link stood when it was last worked out with its file loaded: its origin in plan, its turn, degrees, and how far it
/// is raised, mm. A link placed by base points or shared coordinates keeps it, so it can be pinned there with its file gone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub at: P2,
    pub angle: f64,
    pub raised: f64,
}

/// A schedule view: the elements of category `of` in rows, as the `schedule` command lists them:
/// its `fields` (its category's unless it chooses), of the elements its `filters` keep, sorted by
/// its `sort` fields (by its first unless it says) and, `grouped`, a row for each set of their values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub name: String,
    pub of: String,
    /// A multi-category schedule's categories (`schedule::MULTI`): none, every built one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<crate::schedule::Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<crate::schedule::Filter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<crate::schedule::Sort>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grouped: bool,
    /// A material takeoff's view: what it counts and how it groups it, where `of` is `takeoff`. Its rows are
    /// worked out from the model each time it is drawn (`crate::takeoff`), so an edit changes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeoff: Option<crate::takeoff::Takeoff>,
}

impl Schedule {
    /// The category it's of, as elements name theirs: `room`.
    pub fn category(&self) -> String {
        crate::cmd_helpers::category(&self.of)
    }
}

/// A plan view of a level besides the level's own, as Revit's Duplicate View makes one: it looks at the same model through
/// its own view range, crop and graphics, and holds annotation of its own (a dimension, a tag, a note or a spot elevation says
/// which view it is in). A dependent view, `parent` set, follows its parent's view range and graphics (and so its scale and
/// detail) and has a crop of its own; it shows its parent's annotation as well as its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanView {
    pub level: Guid,
    pub name: String,
    #[serde(default)]
    pub view_range: ViewRange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[P2; 2]>,
    /// What it hides and how it draws the rest.
    #[serde(default, skip_serializing_if = "Graphics::is_default")]
    pub graphics: Graphics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Guid>,
    /// Whether its plan shows what the default 3D view's section box keeps, while it's on: the box's heights as its view
    /// range and its sides as its crop.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub section_box: bool,
    /// What it shows under it, as Archicad's Trace & Reference ([`crate::underlay`]): kept while it is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underlay: Option<crate::underlay::Underlay>,
}

/// A detail view: a fragment of a plan, section or elevation, drawn larger at its own scale, with annotation of its own.
/// Its `region` is in the parent view's coordinates: the south-west and north-east corners in a plan, or its distance along
/// the parent line from its start and its height in a section or an elevation. The fragment follows the model: annotation
/// on it is kept in the parent's coordinates and is drawn at this view's scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailView {
    pub name: String,
    /// The view this is a fragment of.
    pub parent: Guid,
    /// The fragment, in the parent's coordinates, mm: its south-west and north-east corners in a plan, or its start along
    /// the line and its bottom, and its end and its top, in a section or an elevation.
    pub region: [P2; 2],
    /// The paper it stands for, 1 : `scale`.
    pub scale: f64,
    /// Its number on callouts and on its title (`У-03`), kept apart from its name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub number: String,
    /// Where its mark stands in the parent's coordinates; none, just outside the fragment's north-east corner. The leader
    /// runs from the mark to the fragment's boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<P2>,
    /// What it hides and how it draws the rest.
    #[serde(default, skip_serializing_if = "Graphics::is_default")]
    pub graphics: Graphics,
}

impl DetailView {
    /// The middle of its region, in the parent's coordinates.
    pub fn middle(&self) -> P2 {
        (self.region[0] + self.region[1]) * 0.5
    }

    /// What its mark says: its name, without the number the name starts with (`D-01 Corner` reads `Corner`; renamed, the new
    /// name reads as it is). A view named only by its number keeps it.
    pub fn label(&self) -> &str {
        let name = self.name.trim();
        let number = self.number.trim();
        if !number.is_empty()
            && let Some(rest) = name.strip_prefix(number)
        {
            let rest = rest.trim_start();
            if !rest.is_empty() {
                return rest;
            }
        }
        name
    }
}

/// A 3D view, seen from `azimuth` degrees round from east (counter-clockwise) and `elevation`
/// degrees up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View3D {
    pub name: String,
    pub azimuth: f64,
    pub elevation: f64,
    /// What it hides and how it draws the rest.
    #[serde(default, skip_serializing_if = "Graphics::is_default")]
    pub graphics: Graphics,
    /// The box it is cut to, as Revit's Section Box: kept, with its extents, when it's turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_box: Option<SectionBox>,
    /// Seen in perspective, as through a camera, rather than parallel (axonometric): kept, with its lens, when it's turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perspective: Option<Perspective>,
    /// Where the view's camera stands and what it looks at, when it was placed as Revit's Camera tool does (an eye and a
    /// target in the model). None for a view that is fitted over the model rather than through a camera of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<ViewCamera>,
    /// A placed parallel view's centre and vertical framing, in model millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel_frame: Option<ParallelFrame>,
    /// Its Graphic Display Options: edges, silhouettes and ambient shadows.
    #[serde(default, skip_serializing_if = "crate::view3d::DisplayOptions::is_default")]
    pub display: crate::view3d::DisplayOptions,
    /// What it sketches on (`workplane.rs`): the lowest level when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_plane: Option<crate::workplane::WorkPlane>,
    /// What shows where the model doesn't: the canvas's paper, colours or a picture (`view3d::background`).
    #[serde(default, skip_serializing_if = "crate::view3d::background::Background::is_none")]
    pub background: crate::view3d::background::Background,
}

/// A 3D view's camera: the model point its eye stands at, and the model point it looks at, in mm. The view is seen in
/// perspective through its lens, from `eye` toward `target`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewCamera {
    /// Where the camera's eye stands, [x, y, z] mm.
    pub eye: [f64; 3],
    /// What the camera looks at, [x, y, z] mm; never the eye itself.
    pub target: [f64; 3],
}

/// A 3D view's perspective: the focal length of the lens it is seen through, mm on a 35 mm camera (whose film is the
/// picture's width), while it is `on`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Perspective {
    pub lens: f64,
    #[serde(default = "yes")]
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParallelFrame {
    pub target: [f64; 3],
    pub height: f64,
}

impl View3D {
    /// The lens it is seen through while it's in perspective; none while it's parallel.
    pub fn lens(&self) -> Option<f64> {
        self.perspective.filter(|p| p.on).map(|p| p.lens)
    }

    /// The default 3D view, `{3D}`, as it is before anything changes it.
    pub fn default_view() -> View3D {
        View3D {
            name: "{3D}".into(),
            azimuth: crate::view3d::AZIMUTH,
            elevation: crate::view3d::ELEVATION,
            graphics: Graphics::default(),
            section_box: None,
            perspective: None,
            camera: None,
            parallel_frame: None,
            display: Default::default(),
            background: Default::default(),
            work_plane: None,
        }
    }
}

/// A 3D view's section box: six planes square to the axes, from `min` to `max` (mm), keeping what lies between them while it
/// is `on`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

/// A door's or window's tag, showing its mark in the plan of its wall's level, `offset` mm from
/// its centre: it goes where its door or window goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub host: Guid,
    /// The plan view of its host's level it is in, when not the level's own plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<Guid>,
    /// In its plan's reflected ceiling plan rather than its floor plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ceiling: bool,
    pub offset: P2,
    /// A line from the tag to what it names.
    #[serde(default)]
    pub leader: bool,
    /// The field of its host it shows, by the name a schedule of its category gives it (`Type`, `Height`, a project parameter's);
    /// none for the category's usual one (`Tag::usual`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Tag {
    /// The field a tag of category `cat` shows unless it names one: a door's, window's or bar's mark, a room's name, else the type.
    pub fn usual(cat: &str) -> &'static str {
        match cat {
            "door" | "window" | "rebar" => msg!("Mark"),
            "room" => msg!("Name"),
            _ => msg!("Type"),
        }
    }
}

/// A column standing on `level` at `at`, its width along `angle` degrees (counter-clockwise from
/// east): up to `top_level`, or `height` mm tall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    pub at: P2,
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub top_level: Option<Guid>,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub base_offset: f64,
    /// How far above `top_level` its top is.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top_offset: f64,
    /// The roof or floor its top follows from below, as a wall's; a footing has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_top: Option<Guid>,
    /// The roof or floor its base stands on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_base: Option<Guid>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// Revit's Room Bounding: whether it bounds rooms (where it stands at its level's Computation Height). Off, rooms
    /// run through it.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub room_bounding: bool,
    /// The shape another program drew it in ([`ImportedShape`]: a Revit element's own geometry), drawn in 3D in place of its own
    /// while it is the element it was drawn for; once it is edited, it is drawn from its own geometry again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedShape>,
}

/// Which line of a run's section its heights are: the top of it, its middle, or its bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Justify {
    Top,
    #[default]
    #[serde(alias = "center")]
    Centre,
    Bottom,
}

impl Justify {
    /// Its name, as a project file and IFC write it.
    pub fn word(self) -> &'static str {
        match self {
            Justify::Top => "top",
            Justify::Centre => "centre",
            Justify::Bottom => "bottom",
        }
    }

    /// The one `word` names, or `center`.
    pub fn parse(s: &str) -> Option<Justify> {
        match s {
            "top" => Some(Justify::Top),
            "centre" | "center" => Some(Justify::Centre),
            "bottom" => Some(Justify::Bottom),
            _ => None,
        }
    }
}

/// A straight run from `start` to `end` in plan, of a type (a section `width` across and `depth` deep, or round): a beam,
/// and what the other disciplines draw with it, a pipe, a conduit, a cable tray. Its `offset` mm over its `level` is the
/// height of its `justify` line at the start, and `end_offset` at the end (level when none): a sloped run has both, a
/// vertical one the same `start` and `end` and two heights. Its section is square to its axis. `system` names the system it
/// belongs to; schedules group by it. Under several categories, as an opening is a door or a window: `Element::Beam`,
/// `Element::Pipe` and the others `run_arm!` names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    pub start: P2,
    pub end: P2,
    #[serde(default)]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_offset: Option<f64>,
    #[serde(default)]
    pub justify: Justify,
    /// Whether it joins its neighbours at its ends (Revit's Allow Join): on unless turned off, so its ends mitre against
    /// the runs and walls they meet; an unjoined run's ends stay square and follow no one.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub join: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub system: String,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// The shape another program drew it in ([`ImportedShape`]: a Revit run's own geometry, its section and the ends its joins
    /// cut), drawn in 3D in place of its own while it is the run it was drawn for; once it is edited, it is drawn from its own
    /// geometry again. Only a beam, a pipe, a duct or a cable tray carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedShape>,
}

/// A family's type placed: at `at` on `level`, `offset` mm up from it, turned `angle` degrees
/// (counter-clockwise from east) and, `mirrored`, flipped across its own x axis; `params`, its
/// instance parameters' values where they aren't the family's. Hosted on a reference plane (`host`), `level` is its
/// Schedule Level, `at` and `offset` follow the plane, and it may tilt with it (`Model::component_placement`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// Frames in component-local coordinates; None uses the definition test placement. A component whose frame comes from
    /// its adaptive points (this set, or its family adaptive: `Model::placed_by_points`) takes no `host`: `Model::check`
    /// refuses one, and `Model::component_placement` and `Model::settle_hosts` leave it as its points place it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive: Option<crate::adaptive::Placement>,
    pub family: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    pub at: P2,
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    /// Where it lies tilted on no plane (a bolt through a brace, as an IFC file places it): the directions in the model of its
    /// family's x and z, before `angle` turns them about the vertical. None, it stands upright, or as its plane tilts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<[[f64; 3]; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// What a work plane-based component stands on, where that isn't its level: its place on a reference plane, which its
    /// `at` and `offset` are worked out from (`crate::hosting`). None, it is on `level`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Hosted>,
    /// A distribution board's electrical data: its distribution system, its mains and slots and the board that supplies it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<crate::electrical::Panel>,
}

/// A stair from `level` up to `top_level` (or `height` mm), climbing from the middle of its first
/// riser at `start` toward `angle` degrees (counter-clockwise from east): as many risers as keep
/// each no higher than `riser`, a tread `tread` deep between each two; in one straight run, or in
/// runs with a landing between each two.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stair {
    /// Its stair type; none (empty) for one solid down to its level, as stairs always were.
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub type_name: String,
    pub level: Guid,
    #[serde(default)]
    pub top_level: Option<Guid>,
    #[serde(default)]
    pub height: f64,
    /// How far its foot stands below its level, and its top below its top level (negative, above it): a stair that
    /// stops short of the level it climbs to has a top offset, the height it does not climb.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub base_offset: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top_offset: f64,
    /// Drawn along a path: every tread `tread` deep, the whole stair through (on, as it starts); off, each flight's
    /// treads stretch or shrink inside the rules' range so it ends where it was drawn.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub lock_going: bool,
    /// Drawn by hand from a stair that was laid out (Convert to Sketch): what it was, for Convert Back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsketched: Option<Box<Unsketched>>,
    pub start: P2,
    pub angle: f64,
    pub width: f64,
    pub riser: f64,
    pub tread: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub landings: Vec<Landing>,
    /// The line `start` is on: the stair's left edge, its middle or its right edge.
    #[serde(default, skip_serializing_if = "StairLine::is_centre")]
    pub line: StairLine,
    /// How far the stair stands to the left of that line.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    /// A spiral: the stair winds about a centre, every tread a winder, and has no landings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spiral: Option<Spiral>,
    /// A stair drawn along a line: from `start`, segment after segment, each a flight of steps or a landing, straight
    /// or an arc. Such a stair has no `landings` of the other kind: its landings are the segments drawn as them, and
    /// the corners where its flights meet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathSeg>,
    /// A stair drawn by hand: each riser a line of its own, from its first riser up, and the tread after it the ground
    /// between it and the next (or an outline of its own). Such a stair has no landings: a landing is a deep tread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<SketchStep>,
    /// Multistorey: it is the stair of its first storey, and stands again on every level it passes on its way to
    /// its top level, each storey with the risers its own height asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multistorey: bool,
    /// Edges of its landings moved out (or in) from where its layout puts them: an edge no step stands on, of a landing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<LandingEdge>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

/// A landing between two runs of a stair or a ramp: after `at` risers of a stair, or `at` mm up a
/// ramp; then the next run goes on straight (`turn` 0), turned left (90) or right (-90), or back
/// beside the last, to its left (180) or its right (-180); or turned by any angle from 5 to 135 degrees, the two
/// runs then sharing the turn's inside corner. It's as deep as the runs are wide. A stair's turning
/// may wind instead: `winders` treads fanned round the inside corner of the turn, each a riser above the last,
/// where the flat landing would be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Landing {
    pub at: f64,
    #[serde(default)]
    pub turn: f64,
    #[serde(default, skip_serializing_if = "no_winders")]
    pub winders: u32,
    /// How many treads of the flight on each side its winders run into (0: the winders fan round the corner's point).
    /// Balanced so, every tread of the turn has some depth at its narrow end.
    #[serde(default, skip_serializing_if = "no_winders")]
    pub balance: u32,
    /// How wide the run after it is; 0 for as wide as the run before it. Only after a landing that goes straight on,
    /// turns square or turns back.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub width: f64,
    /// How deep it is along the run that climbs onto it; 0 for as deep as the runs are wide. A landing that turns
    /// left or right is no shorter than that, the next run leaving from its far end.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub length: f64,
}

/// A spiral stair's turning: `radius` from its centre to its middle line, the centre to the left of its first riser,
/// looking up (to the right when negative); and through how many degrees it turns in all, `sweep`, or 0 for treads as
/// deep on the middle line as the stair's `tread`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spiral {
    pub radius: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sweep: f64,
}

/// A segment of the line a stair is drawn along: on to the point `to`; a flight of steps, or with `landing` a landing;
/// straight, or with `arc` an arc turning through that many degrees (to the left, or with a minus to the right). Where
/// it is a flight met at a corner by the flight before it, `winders` treads go round that corner in place of a landing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathSeg {
    pub to: P2,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub landing: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub arc: f64,
    #[serde(default, skip_serializing_if = "no_winders")]
    pub winders: u32,
    /// How wide this flight or landing is, where it is not as wide as the stair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
}

/// An edge of a landing moved square to itself: of the `landing`th landing of the stair's first storey, from its foot
/// up, the edge (or the edges in one line) facing `normal` degrees round from the way the stair starts off, moved `by`
/// outward (inward when negative). Only an edge no step stands on moves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandingEdge {
    pub landing: u32,
    pub normal: f64,
    pub by: f64,
}

/// What a stair was before it was converted to a sketch: its foot, its way, its landings, its path, its spiral and its
/// location line; Convert Back makes it that again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unsketched {
    pub start: P2,
    pub angle: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub landings: Vec<Landing>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathSeg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spiral: Option<Spiral>,
    #[serde(default)]
    pub line: StairLine,
    #[serde(default)]
    pub offset: f64,
}

/// A step of a stair drawn by hand: its `riser`, a line from its left end to its right end looking up the stair, and
/// the `outline` of the tread after it, when that is not just the ground between it and the next riser (a landing
/// round a corner).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SketchStep {
    pub riser: [P2; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<P2>,
}

impl SketchStep {
    /// The middle of its riser.
    pub fn mid(&self) -> P2 {
        (self.riser[0] + self.riser[1]) * 0.5
    }
}

/// The line a stair is drawn by, which stays where it is when the stair's width changes: its left edge, its middle or
/// its right edge, looking up it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StairLine {
    Left,
    #[default]
    #[serde(alias = "center")]
    Centre,
    Right,
}

impl StairLine {
    fn is_centre(&self) -> bool {
        *self == StairLine::Centre
    }
}

impl Stair {
    /// The middle of its first riser: `start` is on its location line, and the stair `offset` to the left of where
    /// the line puts it, looking up (to the right when negative).
    pub fn foot(&self) -> P2 {
        let half = match self.line {
            StairLine::Left => -self.width / 2.0,
            StairLine::Centre => 0.0,
            StairLine::Right => self.width / 2.0,
        };
        self.start + heading(self.angle).perp() * (half + self.offset)
    }
}

fn no_winders(n: &u32) -> bool {
    *n == 0
}

impl Landing {
    /// The risers its winders climb past the first of them, which is where a landing would be.
    pub fn wound(&self) -> u32 {
        self.winders.saturating_sub(1)
    }
}

/// A ramp from `level` up to `top_level` (or `height` mm), from the middle of its foot at `start`
/// toward `angle` degrees: rising at its slope, `slope` percent (rise over run), in one run or in
/// runs with a landing between each two. Solid down to its level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ramp {
    /// Its type: what it is built of and how plans draw it; none for a ramp solid to its level drawn as ramps always were.
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub type_name: String,
    pub level: Guid,
    #[serde(default)]
    pub top_level: Option<Guid>,
    #[serde(default)]
    pub height: f64,
    pub start: P2,
    pub angle: f64,
    pub width: f64,
    pub slope: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub landings: Vec<Landing>,
    /// Drawn along a line from `start`: each segment a flight or a landing, straight or an arc, each flight rising at its
    /// own slope. The ramp then climbs as high as its flights take it, and `landings` are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<RampSeg>,
    /// Sketched: its two sides (boundary lines) and its run lines ([`RAMP_RUN`] in their `style`), the first its start,
    /// the second its end, and each two more the two ends of a landing. It climbs from its start to its end, rising at
    /// one slope over its flights.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<crate::sketch::SketchLine>,
    /// It climbs the other way: its top where its foot was drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
    /// The line its `path` is drawn along: its left edge, its middle or its right edge, looking up it as drawn.
    #[serde(default, skip_serializing_if = "StairLine::is_centre")]
    pub line: StairLine,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

/// What a ramp's sketch line holds in its `style` when it is a run line (its start, its end, a landing's end), not a side.
pub const RAMP_RUN: &str = "ramp run";

/// A segment of the line a ramp is drawn along: on to the point `to`; a flight, or with `landing` a flat landing; straight,
/// or with `arc` an arc turning through that many degrees (to the left, or with a minus to the right). A flight rises at
/// its own `slope` (percent), or the ramp's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RampSeg {
    pub to: P2,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub landing: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub arc: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope: Option<f64>,
}

/// A side of a stair or a ramp, going up it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Left,
    Right,
}

/// A railing: along a side of a stair or a ramp, `host`, climbing with it; or along `path` on its
/// level, `base_offset` mm above it. Its rail is its type's height over what it runs along.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Railing {
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<P2>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub base_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Guid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// More hosts its heights follow: stairs, ramps and floors. Where its line passes over one (its `host` first, then
    /// these in order) it stands on that one's top; where over none, it keeps the height it had last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<Guid>,
    /// Mirrored across its line: each part's offset to the other side, so a handrail to the left of the line falls to its
    /// right (into the stair, not outside it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// Its parts changed by hand: one left out, a post's or a baluster's height, a rail's ends run on, another material,
    /// a part's own values of parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<RailingPartEdit>,
}

/// Which part of a railing: its `kind`, the type's part it is by `name` (none for a panel) and the `index`th of that part
/// along the railing, counting from its start (a rail's pieces where it stops at a step, a post's or a baluster's places,
/// a panel's bays).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartAt {
    pub kind: RailingPartKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub index: usize,
}

/// What kind of part of a railing: each is a category of its own (`railingrail`, …), as IFC has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RailingPartKind {
    #[default]
    Rail,
    Post,
    Baluster,
    Panel,
}

impl RailingPartKind {
    /// Its category.
    pub fn category(self) -> &'static str {
        match self {
            RailingPartKind::Rail => "railingrail",
            RailingPartKind::Post => "railingpost",
            RailingPartKind::Baluster => "railingbaluster",
            RailingPartKind::Panel => "railingpanel",
        }
    }
}

/// One part of a railing as changed by hand, apart from its type: `excluded` (deleted from the pattern), a post's or a
/// baluster's `height` from its bottom, a rail's ends run on `extend_start` and `extend_end` past what its type says,
/// `material` instead of its type's, and its values of the project's instance parameters for its category.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailingPartEdit {
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    pub at: PartAt,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub excluded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub extend_start: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub extend_end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

impl RailingPartEdit {
    /// Whether it changes nothing: what is kept of it once its last change is taken off.
    pub fn is_empty(&self) -> bool {
        !self.excluded
            && self.height.is_none()
            && self.extend_start == 0.0
            && self.extend_end == 0.0
            && self.material.is_none()
            && self.params.is_empty()
    }
}

impl crate::library::HasPart for RailingPartEdit {
    fn ident(&mut self) -> (&mut crate::ids::Id, &mut crate::ids::Guid) {
        (&mut self.id, &mut self.guid)
    }
}

/// A roof on `level`, its base `offset` mm above it. By its footprint: its eaves along `boundary`
/// and round its `courtyards` (holes in it), reaching its base `overhang` mm in from them; flat at
/// `slope` 0, else each edge sloping up at `slope` degrees, or at its own in `slopes` (edge i from point i to the next, the
/// courtyards' numbered on after the boundary's, as `gables` numbers them; 0, or none listed, for the roof's), hips and valleys
/// where slopes meet, but the edges in `gables` left upright whatever their slopes; `gable` leaves a rectangle's two short
/// ends upright. Or by its
/// `extrusion`. Holed through by `openings` in plan, and where it runs into the roof it `join`s,
/// it ends at that one's top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundary: Vec<P2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub courtyards: Vec<Vec<P2>>,
    #[serde(default)]
    pub slope: f64,
    /// Degrees for each edge of its footprint, numbered as `gables` numbers them: 0 for an edge that takes the roof's `slope`.
    /// Empty: every edge does. Only a pitched roof by footprint uses them (a flat one keeps them, as it keeps its gables).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slopes: Vec<f64>,
    #[serde(default)]
    pub overhang: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gables: Vec<usize>,
    #[serde(default)]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<Vec<P2>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<Guid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extrusion: Option<Extrusion>,
    /// The sketch it was drawn or last edited by: its lines, each a part with an id and a GUID of its own. Empty when it
    /// was made another way (over the walls, from a file); Edit Boundary then starts from its outline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<crate::sketch::SketchLine>,
    /// Points and split lines on its top, as a floor's (`Floor::shape`): only a flat roof by footprint has them, its
    /// underside following its top.
    #[serde(default, skip_serializing_if = "Shape::is_empty")]
    pub shape: Shape,
    /// Its framing type (`types.framing`), whose rafters, ridge boards, rims, trimmers and blocking are worked out from it
    /// ([`crate::framing::roof`]); none, it isn't framed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<String>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// The shape another program drew it in ([`ImportedShape`]: a Revit element's own geometry), drawn in 3D in place of its own
    /// while it is the element it was drawn for; once it is edited, it is drawn from its own geometry again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedShape>,
}

impl Element {
    /// The sketch it keeps, when it's of a kind drawn by one: a floor's, a ceiling's, a roof's, a shaft's.
    pub fn sketch(&self) -> Option<&Vec<crate::sketch::SketchLine>> {
        match self {
            Element::Floor(f) => Some(&f.sketch),
            Element::Ceiling(c) => Some(&c.sketch),
            Element::Roof(r) => Some(&r.sketch),
            Element::Shaft(sh) => Some(&sh.sketch),
            Element::FilledRegion(r) => Some(&r.sketch),
            Element::Ramp(r) => Some(&r.sketch),
            _ => None,
        }
    }

    /// Its shape, when it's of a kind that has one: a floor's or a roof's.
    pub fn shape(&self) -> Option<&Shape> {
        match self {
            Element::Floor(f) => Some(&f.shape),
            Element::Roof(r) => Some(&r.shape),
            Element::Toposolid(t) => Some(&t.shape),
            _ => None,
        }
    }

    pub fn shape_mut(&mut self) -> Option<&mut Shape> {
        match self {
            Element::Floor(f) => Some(&mut f.shape),
            Element::Roof(r) => Some(&mut r.shape),
            Element::Toposolid(t) => Some(&mut t.shape),
            _ => None,
        }
    }

    pub fn sketch_mut(&mut self) -> Option<&mut Vec<crate::sketch::SketchLine>> {
        match self {
            Element::Floor(f) => Some(&mut f.sketch),
            Element::Ceiling(c) => Some(&mut c.sketch),
            Element::Roof(r) => Some(&mut r.sketch),
            Element::Shaft(sh) => Some(&mut sh.sketch),
            Element::FilledRegion(r) => Some(&mut r.sketch),
            Element::Ramp(r) => Some(&mut r.sketch),
            _ => None,
        }
    }
}

impl Roof {
    /// Why it can't take a shape: only a flat roof by footprint, joining none, has its top folded by points and split
    /// lines. None when it can.
    pub fn unshapeable(&self) -> Option<&'static str> {
        if self.extrusion.is_some() {
            Some("an extruded roof takes its shape from its profile: only a flat roof by footprint takes points and split lines")
        } else if self.slope != 0.0 {
            Some(
                "a pitched roof's slopes come from its `slope`: only a flat roof takes points and split lines: `modify` its `slope` to 0, or `reset_shape`",
            )
        } else if self.join.is_some() {
            Some("a roof joining another ends at that one's top: only a flat roof joining none takes points and split lines")
        } else {
            None
        }
    }

    /// Its footprint's edges as `gables` numbers them: its boundary's, then each courtyard's.
    pub fn edges(&self) -> impl Iterator<Item = (P2, P2)> + '_ {
        geom::ring_edges(&self.boundary).chain(self.courtyards.iter().flat_map(|c| geom::ring_edges(c)))
    }

    /// The slope of each edge of its footprint, degrees, as `edges` numbers them: its own in `slopes`, else the roof's.
    pub fn edge_slopes(&self) -> Vec<f64> {
        (0..self.edges().count()).map(|i| self.slopes.get(i).copied().filter(|s| *s > 0.0).unwrap_or(self.slope)).collect()
    }
}

/// The effective pitches of a footprint roof's defining edges, excluding its upright gables.
pub struct RoofPitchSummary {
    /// None when those edges have different pitches.
    pub common: Option<f64>,
    /// At least one defining edge has an explicit pitch of its own.
    pub individual: bool,
}

/// An extrusion roof's shape: its underside's profile in the upright plane through `line`, points
/// `[along, up]` mm along it from its start and up from the roof's base, swept square to it from
/// `from` to `to` mm to its left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extrusion {
    pub line: [P2; 2],
    pub profile: Vec<P2>,
    #[serde(default)]
    pub from: f64,
    pub to: f64,
}

/// The most points a pitched roof's footprint has: where its slopes meet takes time to find.
pub const MAX_ROOF_POINTS: usize = 256;

/// One of a roof's slopes: the loops round it in plan (its outline counter-clockwise, then any
/// holes in it, clockwise), and the plane its underside lies in.
pub type Slope = (Vec<Vec<P2>>, walls::Plane);

/// The way `angle` degrees (counter-clockwise from east) points.
pub fn heading(angle: f64) -> P2 {
    let a = angle.to_radians();
    P2(a.cos(), a.sin())
}

/// A section or an elevation: a vertical view along the line from `start` to `end`, looking to
/// its left. A section cuts the model at its line; an elevation's line lies outside the building,
/// looking at it. It sees from `near` mm past its line (its line without one) to `depth` mm past it,
/// or everything without a far clip; cropped, only from the height `crop[0]` up to `crop[1]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    /// The section or elevation type; none, the project's default.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// Its number (`1`, `А`); none, not numbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    pub start: P2,
    pub end: P2,
    /// Its near clip: how far past its line the band it sees starts, mm. None is 0, its line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<f64>,
    /// Its far clip: how far past its line the band it sees ends, mm. None sees everything.
    #[serde(default)]
    pub depth: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[f64; 2]>,
    /// The line an elevation looks at, square to it from whichever side its mark stands on (`elevation.rs`): the edge it
    /// was placed on, kept as a line of its own, not a tie to what had the edge. One of FORMAT 18's, as `mark` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<[P2; 2]>,
    /// Where an elevation's mark stands in plan, apart from its line; none: at the line's middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<P2>,
    /// What it hides and how it draws the rest.
    #[serde(default, skip_serializing_if = "Graphics::is_default")]
    pub graphics: Graphics,
    /// What it shows under it, as Archicad's Trace & Reference ([`crate::underlay`]): kept while it is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underlay: Option<crate::underlay::Underlay>,
}

impl Section {
    /// The way it looks: square to its line, to the left.
    pub fn looking(&self) -> P2 {
        (self.end - self.start).unit().perp()
    }
}

/// The side of the building an elevation shows: North shows the north side, looking south.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Facing {
    North,
    South,
    East,
    West,
}

impl Facing {
    pub const ALL: [Facing; 4] = [Facing::North, Facing::South, Facing::East, Facing::West];

    pub fn name(self) -> &'static str {
        match self {
            Facing::North => msg!("North"),
            Facing::South => msg!("South"),
            Facing::East => msg!("East"),
            Facing::West => msg!("West"),
        }
    }

    /// A side by its name, in any language there is.
    pub fn parse(s: &str) -> Option<Facing> {
        Facing::ALL.into_iter().find(|f| Language::ALL.iter().any(|l| l.find(s, &[f.name()]).is_some()))
    }

    /// Out of the building, toward its side.
    fn out(self) -> P2 {
        match self {
            Facing::North => P2(0.0, 1.0),
            Facing::South => P2(0.0, -1.0),
            Facing::East => P2(1.0, 0.0),
            Facing::West => P2(-1.0, 0.0),
        }
    }
}

/// How a sheet lies on its paper: landscape (as `paper` gives a named size) or portrait (its sides swapped).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetOrientation {
    /// Wider than tall: a named size as `paper` gives it, or a custom size as typed.
    #[default]
    Landscape,
    /// Taller than wide: the size's width and height swapped.
    Portrait,
}

fn is_landscape(o: &SheetOrientation) -> bool {
    *o == SheetOrientation::Landscape
}

/// A sheet: named landscape paper or custom width by height in mm, with an optional title block and views on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    pub number: String,
    pub name: String,
    pub size: String,
    /// Whether it lies landscape (the default) or portrait on that paper.
    #[serde(default, skip_serializing_if = "is_landscape")]
    pub orientation: SheetOrientation,
    /// The project's title block it's drawn with (`Model::title_blocks`), by name; empty, the built-in title box; `none`
    /// ([`crate::titleblock::NONE`]), no title block at all: no border, title box or folding marks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title_block: String,
    /// Its values of its title block's sheet fields (and of an automatic field it gives one to), by uppercase key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
}

impl Sheet {
    /// Whether it's drawn with no title block at all ([`crate::titleblock::NONE`]): no border, title box or folding marks.
    pub fn has_no_title_block(&self) -> bool {
        self.title_block == crate::titleblock::NONE
    }

    /// The paper it's on, width and height in mm: its size as `paper` gives it, its sides swapped when it's portrait.
    pub fn paper(&self) -> Option<P2> {
        let P2(width, height) = paper(&self.size)?;
        Some(match self.orientation {
            SheetOrientation::Landscape => P2(width, height),
            SheetOrientation::Portrait => P2(height, width),
        })
    }
}

/// Minimum custom paper side in mm. `Model::check` also asks a sheet's paper to hold its standard's title block inside its
/// margins (`SheetMargins::least_paper`): 210 mm wide, 211.75 under ANSI, unless it has none.
pub const MIN_PAPER: f64 = 100.0;
/// Maximum custom paper side in mm: the longest named side (ARCH E, 48 in).
pub const MAX_PAPER: f64 = 1219.2;

/// The ISO aliases also name their bare format in margins and folding marks.
pub(crate) fn paper_name(size: &str) -> String {
    let upper = size.trim().to_ascii_uppercase();
    let iso = upper.strip_prefix("ISO").map(str::trim_start).unwrap_or(&upper);
    if matches!(iso, "A0" | "A1" | "A2" | "A3" | "A4" | "B1" | "B2" | "B3" | "B4") { iso.into() } else { upper }
}

/// The named paper sizes, in the order the interface lists them: the ISO A and B series, the US architectural and
/// engineering sizes, and SUPER B.
pub const PAPER_SIZES: &[&str] = &[
    "A0", "A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4", "ANSI A", "ANSI B", "ANSI C", "ANSI D", "ANSI E", "ARCH A", "ARCH B", "ARCH C",
    "ARCH D", "ARCH E", "ARCH E1", "ARCH E2", "ARCH E3", "SUPER B",
];

/// The named paper `size` names, if it names one: `A3` and `ISO a3` do, an alias such as `ARCHE1` or a custom
/// `width x height` does not.
pub fn named_paper(size: &str) -> Option<&'static str> {
    let name = paper_name(size);
    PAPER_SIZES.iter().copied().find(|paper| *paper == name.as_str())
}

/// Paper width and height in mm: named sizes are landscape; custom `widthxheight` keeps its order.
pub fn paper(size: &str) -> Option<P2> {
    match paper_name(size).as_str() {
        "A0" => Some(P2(1189.0, 841.0)),
        "A1" => Some(P2(841.0, 594.0)),
        "A2" => Some(P2(594.0, 420.0)),
        "A3" => Some(P2(420.0, 297.0)),
        "A4" => Some(P2(297.0, 210.0)),
        "B1" => Some(P2(1000.0, 707.0)),
        "B2" => Some(P2(707.0, 500.0)),
        "B3" => Some(P2(500.0, 353.0)),
        "B4" => Some(P2(353.0, 250.0)),
        // US Architectural sizes (landscape, mm)
        "ARCH A" | "ARCHA" => Some(P2(304.8, 228.6)),
        "ARCH B" | "ARCHB" => Some(P2(457.2, 304.8)),
        "ARCH C" | "ARCHC" => Some(P2(609.6, 457.2)),
        "ARCH D" | "ARCHD" => Some(P2(914.4, 609.6)),
        "ARCH E" | "ARCHE" => Some(P2(1219.2, 914.4)),
        "ARCH E1" | "ARCHE1" => Some(P2(1066.8, 762.0)),
        "ARCH E2" | "ARCHE2" => Some(P2(965.2, 660.4)),
        "ARCH E3" | "ARCHE3" => Some(P2(990.6, 685.8)),
        // ANSI Engineering sizes (landscape, mm)
        "ANSI A" | "ANSIA" | "LETTER" => Some(P2(279.4, 215.9)),
        "ANSI B" | "ANSIB" | "TABLOID" | "LEDGER" => Some(P2(431.8, 279.4)),
        "ANSI C" | "ANSIC" => Some(P2(558.8, 431.8)),
        "ANSI D" | "ANSID" => Some(P2(863.6, 558.8)),
        "ANSI E" | "ANSIE" => Some(P2(1117.6, 863.6)),
        "SUPER B" | "SUPERB" | "SUPER-B" => Some(P2(482.6, 330.2)),
        custom => {
            let (width, height) = custom.split_once(['X', '×'])?;
            let width: f64 = width.trim().parse().ok()?;
            let height: f64 = height.trim().parse().ok()?;
            ((MIN_PAPER..=MAX_PAPER).contains(&width) && (MIN_PAPER..=MAX_PAPER).contains(&height)).then_some(P2(width, height))
        }
    }
}

/// A view on a sheet: a level's plan, a section, an elevation, a schedule or a 3D view, its middle
/// `at` mm from the paper's bottom left corner, at 1 : `scale` (a schedule keeps its own size).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub sheet: Guid,
    pub view: Guid,
    pub at: P2,
    pub scale: f64,
    /// Degrees counter-clockwise about `at`, in `[0, 360)`: how far it is turned on its sheet. Written only when it
    /// isn't 0, one of FORMAT 21's.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    /// Whether it takes its view's scale as that changes, as a viewport placed without one does; one placed at a
    /// scale of its own (`place` with `scale`) keeps it, and `scale` leaves it where it is. Written only when off, one of
    /// FORMAT 18's.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub follow_scale: bool,
    /// A section's number on this sheet, if given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail_number: Option<u64>,
}

/// `degrees` brought into `[0, 360)`, counter-clockwise: what a viewport's `angle` is kept as. A number that isn't
/// finite is returned as it is, for `Model::check` to refuse.
pub fn normalize_angle(degrees: f64) -> f64 {
    if !degrees.is_finite() {
        return degrees;
    }
    let a = degrees.rem_euclid(360.0);
    if a == 360.0 { 0.0 } else { a }
}

/// A pattern for the element of any run category, its run bound as `$r`: a tab adds its categories here, and every place
/// that treats runs alike takes them.
macro_rules! run_arm {
    ($r:pat) => {
        Element::Beam($r)
            | Element::StripFooting($r)
            | Element::Pipe($r)
            | Element::Duct($r)
            | Element::Conduit($r)
            | Element::CableTray($r)
            | Element::Wire($r)
            | Element::DownConductor($r)
            | Element::GroundConductor($r)
            | Element::Cable($r)
    };
}
pub(crate) use run_arm;

/// The references of `$e` (an element, by `&` or `&mut` as `$($m)?` says), each given to `$f`.
macro_rules! visit_refs {
    ($e:expr, $f:expr, $($m:tt)?) => {{
        let f: &mut dyn FnMut(& $($m)? Guid) = $f;
        match $e {
            // A view's graphics, as `views_graphics` gives them.
            Element::Level(Level { underlay, view_range, .. }) => {
                if let Some(u) = underlay { f(& $($m)? u.view) }
                // The levels its view range's planes are measured from.
                for b in [& $($m)? view_range.top_from, & $($m)? view_range.bottom_from, & $($m)? view_range.depth_from] {
                    if let crate::view_range::Base::Level(g) = b { f(g) }
                }
            }
            Element::Section(Section { underlay, .. }) | Element::Elevation(Section { underlay, .. }) => {
                if let Some(u) = underlay { f(& $($m)? u.view) }
            }
            Element::View3D(v) => {
                if let Some(wp) = & $($m)? v.work_plane {
                    if let Some(g) = & $($m)? wp.level {
                        f(g)
                    }
                    if let Some(g) = & $($m)? wp.ref_plane {
                        f(g)
                    }
                }
            }
            Element::PanelSchedule(ps) => f(& $($m)? ps.panel),
            Element::RebarDetail(rd) => f(& $($m)? rd.host),
            Element::Schedule(sc) => {
                if let Some(t) = & $($m)? sc.takeoff
                    && let Some(g) = & $($m)? t.level
                {
                    f(g)
                }
            }
            Element::Grid(_) | Element::RefPlane(_) | Element::Sheet(_) | Element::Link(_) | Element::ProjectInfo(_) => {}
            Element::PlanView(v) => {
                f(& $($m)? v.level);
                if let Some(g) = & $($m)? v.parent { f(g) }
                if let Some(u) = & $($m)? v.underlay { f(& $($m)? u.view) }
                for b in [& $($m)? v.view_range.top_from, & $($m)? v.view_range.bottom_from, & $($m)? v.view_range.depth_from] {
                    if let crate::view_range::Base::Level(g) = b { f(g) }
                }
            }
            Element::DetailView(v) => f(& $($m)? v.parent),
            Element::Wall(w) => {
                f(& $($m)? w.level);
                if let Some(g) = & $($m)? w.top_level { f(g) }
                if let Some(g) = & $($m)? w.attach_top { f(g) }
                if let Some(g) = & $($m)? w.attach_base { f(g) }
                if let Some(p) = & $($m)? w.panel_of { f(& $($m)? p.host) }
            }
            Element::Floor(Floor { level, .. }) | Element::Ceiling(Ceiling { level, .. }) => f(level),
            Element::Room(Room { level, top_level, floor, ceiling, .. }) => {
                f(level);
                if let Some(g) = top_level { f(g) }
                if let Finish::Connected(g) = floor { f(g) }
                if let Finish::Connected(g) = ceiling { f(g) }
            }
            Element::Shaft(Shaft { level, top_level, .. })
            | Element::Mass(Mass { level, top_level, .. })
            | Element::Stair(Stair { level, top_level, .. })
            | Element::Ramp(Ramp { level, top_level, .. }) => {
                f(level);
                if let Some(g) = top_level { f(g) }
            }
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => {
                f(& $($m)? c.level);
                if let Some(g) = & $($m)? c.top_level { f(g) }
                if let Some(g) = & $($m)? c.attach_top { f(g) }
                if let Some(g) = & $($m)? c.attach_base { f(g) }
            }
            Element::Door(o) | Element::Window(o) => f(& $($m)? o.host),
            Element::Dimension(d) => {
                f(& $($m)? d.level);
                if let Some(g) = & $($m)? d.view { f(g) }
                // A reference to a linked model's element points at its link: its `id` is the linked file's.
                for r in & $($m)? d.refs {
                    match & $($m)? r.link {
                        Some(link) => f(link),
                        None => f(& $($m)? r.id),
                    }
                }
            }
            Element::Tag(t) => {
                f(& $($m)? t.host);
                if let Some(g) = & $($m)? t.view { f(g) }
            }
            Element::Dimension3D(d) => f(& $($m)? d.view),
            Element::Viewport(v) => {
                f(& $($m)? v.sheet);
                f(& $($m)? v.view);
            }
            run_arm!(r) => f(& $($m)? r.level),
            Element::Component(c) => {
                f(& $($m)? c.level);
                if let Some(Hosted { host: HostRef::Plane(g) | HostRef::Face { element: g, .. }, .. }) = & $($m)? c.host { f(g) }
                if let Some(p) = & $($m)? c.panel
                    && let Some(g) = & $($m)? p.supply_from
                {
                    f(g)
                }
            }
            Element::Railing(r) => {
                f(& $($m)? r.level);
                if let Some(g) = & $($m)? r.host { f(g) }
                for g in & $($m)? r.hosts { f(g) }
            }
            Element::Roof(r) => {
                f(& $($m)? r.level);
                if let Some(g) = & $($m)? r.join { f(g) }
            }
            Element::Text(n) => f(& $($m)? n.view),
            Element::Annotation(a) => f(& $($m)? a.view),
            Element::Table(t) => f(& $($m)? t.view),
            Element::NorthArrow(n) => f(& $($m)? n.view),
            Element::DetailLine(l) => f(& $($m)? l.view),
            Element::FilledRegion(r) => f(& $($m)? r.view),
            Element::DetailGroup(g) => {
                f(& $($m)? g.view);
                for s in & $($m)? g.members {
                    if !s.element.is_nil() { f(& $($m)? s.element) }
                }
            }
            Element::ModelGroup(g) => {
                f(& $($m)? g.level);
                for l in & $($m)? g.levels {
                    f(l)
                }
                for s in & $($m)? g.members {
                    if !s.element.is_nil() { f(& $($m)? s.element) }
                }
            }
            Element::RepeatingDetail(r) => f(& $($m)? r.view),
            Element::Spot(s) => {
                f(& $($m)? s.view);
                if let Some(g) = & $($m)? s.host { f(g) }
            }
            Element::PointCloud(pc) => f(& $($m)? pc.level),
            Element::CadImport(ci) => {
                f(& $($m)? ci.level);
                if let Some(g) = & $($m)? ci.view { f(g) }
            }
            Element::Image(im) => {
                f(& $($m)? im.level);
                if let Some(g) = & $($m)? im.view { f(g) }
            }
            Element::RoomSeparator(rs) => f(& $($m)? rs.level),
            Element::PropertyLine(pl) => f(& $($m)? pl.level),
            Element::Toposolid(t) => f(& $($m)? t.level),
            Element::Circuit(c) => {
                f(& $($m)? c.panel);
                for g in & $($m)? c.devices {
                    f(g)
                }
            }
            Element::Rebar(rb) => {
                f(& $($m)? rb.level);
                if let Some(g) = & $($m)? rb.host { f(g) }
            }
            Element::FramingMember(mb) => {
                if let Some(g) = & $($m)? mb.host { f(g) }
                if let Some(g) = & $($m)? mb.system { f(g) }
            }
            Element::FramingSystem(sys) => {
                if let Some(g) = & $($m)? sys.host { f(g) }
                for g in & $($m)? sys.members {
                    f(g)
                }
            }
        }
    }};
}

/// A framing system's type: its kind, the rule it starts from, and the section of each role's members, so switching an
/// existing system to another type changes what it is configured to build without moving its contour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FramingSystemType {
    pub kind: SystemKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub framing_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// The section of each role's members (`stud`, `joist`, `rafter`…), by the role's name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sections: BTreeMap<String, MemberSection>,
}

impl Default for FramingSystemType {
    fn default() -> Self {
        FramingSystemType {
            kind: SystemKind::Manual,
            framing_type: None,
            spacing: None,
            thickness: None,
            depth: None,
            header_height: None,
            material: None,
            density: None,
            direction: None,
            sections: BTreeMap::new(),
        }
    }
}

impl FramingSystemType {
    /// The rule a system of this type starts from: the Framing Type it names, with this type's direction, and its old fields
    /// where a file still has them (one made before the Framing Type was required).
    pub fn rule(&self, m: &Model) -> FramingRule {
        let ft = self.framing_type.as_deref().and_then(|n| m.types.framing.get(n));
        FramingRule {
            framing_type: self.framing_type.clone().filter(|n| !n.is_empty()),
            spacing: ft.map(|t| t.spacing).or(self.spacing),
            thickness: ft.map(|t| t.thickness).or(self.thickness),
            depth: ft.map(|t| t.depth).or(self.depth),
            header_height: self.header_height,
            openings: None,
            direction: ft.and_then(|t| t.direction.clone()).or_else(|| self.direction.clone()),
            offset: None,
            length: None,
            material: ft.and_then(|t| t.material.clone()).or_else(|| self.material.clone()),
            density: self.density,
        }
    }
}

/// The section of one role's framing members, as its Framing System type sets it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MemberSection {
    pub width: f64,
    pub depth: f64,
    pub plies: u32,
    pub plies_axis: PliesAxis,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub material: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
}

impl Default for MemberSection {
    fn default() -> Self {
        MemberSection { width: 38.0, depth: 89.0, plies: 1, plies_axis: PliesAxis::Width, material: String::new(), density: None }
    }
}

/// A framing member: one piece of a wall's, a floor's or a roof's framing, placed in the model rather than worked out
/// from what it frames. Its axis runs from `start` to `end`; `width_axis` and `depth_axis` are unit directions square to
/// that axis and to each other, its section laid out along them. `plies` pieces stand side by side along `width_axis`, or
/// stacked along `depth_axis` when `plies_axis` is `depth`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramingMember {
    /// Its key in its system: `stud/0`, `header/<guid>`… A key is one member's within its system, and stays with the
    /// member when a command changes it by key.
    pub key: String,
    pub role: crate::framing::Role,
    /// The wall, floor or roof it belongs to, where it belongs to one.
    #[serde(default)]
    pub host: Option<Guid>,
    /// The framing system it is in, where it is in one.
    #[serde(default)]
    pub system: Option<Guid>,
    /// The axis it runs along, mm.
    pub start: [f64; 3],
    pub end: [f64; 3],
    /// One ply's section, mm.
    pub width: f64,
    pub depth: f64,
    #[serde(default = "one_ply")]
    pub plies: u32,
    #[serde(default)]
    pub plies_axis: PliesAxis,
    /// The unit direction its width runs in, square to its axis.
    pub width_axis: [f64; 3],
    /// The unit direction its depth runs in, square to its axis and to `width_axis`.
    pub depth_axis: [f64; 3],
    /// A material of the project's library, usually `Timber`.
    #[serde(default)]
    pub material: String,
    /// Its density, kg/m³; none, so it has no mass.
    #[serde(default)]
    pub density: Option<f64>,
    /// Its values of the project's parameters.
    #[serde(default)]
    pub params: BTreeMap<String, serde_json::Value>,
}

fn one_ply() -> u32 {
    1
}

impl FramingMember {
    /// Its axis from `start` to `end`, as a vector.
    pub fn axis(&self) -> [f64; 3] {
        std::array::from_fn(|i| self.end[i] - self.start[i])
    }

    /// Its length along its axis, mm.
    pub fn length(&self) -> f64 {
        let a = self.axis();
        (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
    }

    /// Its full width across its plies, mm.
    pub fn full_width(&self) -> f64 {
        match self.plies_axis {
            PliesAxis::Width => self.width * f64::from(self.plies),
            PliesAxis::Depth => self.width,
        }
    }

    /// Its full depth across its plies, mm.
    pub fn full_depth(&self) -> f64 {
        match self.plies_axis {
            PliesAxis::Width => self.depth,
            PliesAxis::Depth => self.depth * f64::from(self.plies),
        }
    }

    /// Its volume, mm³.
    pub fn volume(&self) -> f64 {
        self.width * self.depth * f64::from(self.plies) * self.length()
    }

    /// Its mass, kg: its volume in m³ times its density; none without one.
    pub fn mass(&self) -> Option<f64> {
        self.density.map(|d| self.volume() / 1e9 * d)
    }

    /// Its section as a schedule shows it: `38 x 89`, or `2 x 38 x 184` for two plies.
    pub fn section(&self) -> String {
        let number = |x: f64| {
            let r = (x * 1000.0).round() / 1000.0 + 0.0;
            if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") }
        };
        match self.plies {
            1 => format!("{} x {}", number(self.width), number(self.depth)),
            n => format!("{n} x {} x {}", number(self.width), number(self.depth)),
        }
    }

    /// Its eight corners, the four at `start` then the four at `end`.
    pub fn corners(&self) -> [[f64; 3]; 8] {
        let (w, d) = (self.full_width() / 2.0, self.full_depth() / 2.0);
        let mut out = [[0.0; 3]; 8];
        for (i, at) in [self.start, self.end].into_iter().enumerate() {
            for (k, (sw, sd)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
                for j in 0..3 {
                    out[i * 4 + k][j] = at[j] + w * sw * self.width_axis[j] + d * sd * self.depth_axis[j];
                }
            }
        }
        out
    }

    /// A plane at height `z` cut through its box, in plan: a few points, counter-clockwise, or none where the plane misses
    /// it.
    pub fn cut_at(&self, z: f64) -> Vec<crate::geom::P2> {
        let c = self.corners();
        let edges = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)];
        let mut pts = Vec::new();
        for (a, b) in edges {
            let (p, q) = (c[a], c[b]);
            if (p[2] - z).abs() < TOL {
                pts.push(crate::geom::P2(p[0], p[1]));
            }
            if (p[2] < z) != (q[2] < z) {
                let t = (z - p[2]) / (q[2] - p[2]);
                pts.push(crate::geom::P2(p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t));
            }
        }
        crate::geom::hull(pts)
    }
}

/// Which way the plies of a framing member are laid: side by side along its width, or stacked along its depth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PliesAxis {
    #[default]
    Width,
    Depth,
}

/// What a framing system is of: a wall, a floor's joists, a roof's rafters, or members placed by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemKind {
    Wall,
    Joists,
    Rafters,
    Manual,
}

impl SystemKind {
    pub const ALL: [SystemKind; 4] = [SystemKind::Wall, SystemKind::Joists, SystemKind::Rafters, SystemKind::Manual];

    pub fn name(self) -> &'static str {
        match self {
            SystemKind::Wall => "wall",
            SystemKind::Joists => "joists",
            SystemKind::Rafters => "rafters",
            SystemKind::Manual => "manual",
        }
    }

    pub fn parse(name: &str) -> Option<SystemKind> {
        SystemKind::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// The rule a framing system was generated by: what a plugin asked for. The core keeps it as it is and never works it out
/// again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FramingRule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub framing_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_height: Option<f64>,
    /// The openings the framing was laid out round, as the plugin wrote them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub openings: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
}

/// A framing system: the owner of a set of framing members, on a wall, a floor or a roof, or along a path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramingSystem {
    pub name: String,
    /// Its type, one of the project's Framing System types; none, its settings stand as it has them.
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub type_name: String,
    /// The wall, floor or roof it frames, if any.
    #[serde(default)]
    pub host: Option<Guid>,
    /// The axis of a system of beams, if any: its two ends in plan. A system has a host or a path, never both.
    #[serde(default)]
    pub path: Option<[crate::geom::P2; 2]>,
    /// Where a manual system stands in plan, for its dashed contour when it has no members; none, the project origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// Its editable box, once its grips are dragged; none, the box its host, path, members or `at` gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub envelope: Option<[[f64; 3]; 2]>,
    /// Its own contour in plan, drawn by `edit_boundary` like a floor's; none, the contour its host, path, members or `at`
    /// gives. Any simple polygon, not only a rectangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<crate::geom::P2>>,
    /// Holes in its contour, as a floor's openings: no member is laid in them. Only with an `outline`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<crate::geom::P2>>,
    pub kind: SystemKind,
    #[serde(default)]
    pub rule: FramingRule,
    /// Its members, by GUID, as the members' own `system` fields say.
    #[serde(default)]
    pub members: Vec<Guid>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "category", rename_all = "lowercase")]
pub enum Element {
    Level(Level),
    Grid(Grid),
    /// A reference plane of the project, which work plane-based components are hosted on.
    #[serde(rename = "refplane")]
    RefPlane(ReferencePlane),
    Wall(Wall),
    Floor(Floor),
    Ceiling(Ceiling),
    Shaft(Shaft),
    Mass(Mass),
    /// A solid topographic element: the site's ground, on a level.
    Toposolid(Toposolid),
    Door(Opening),
    Window(Opening),
    Room(Room),
    /// A room separation line: it bounds rooms and builds nothing.
    #[serde(rename = "roomseparator")]
    RoomSeparator(RoomSeparator),
    PropertyLine(PropertyLine),
    Dimension(Dimension),
    /// A dimension in a 3D view, between points or edges of the model.
    Dimension3D(Dimension3D),
    Tag(Tag),
    Section(Section),
    Elevation(Section),
    Sheet(Sheet),
    Viewport(Viewport),
    Column(Column),
    /// A column of the structure: the same shape as an architectural one, its own category and types.
    StructuralColumn(Column),
    /// An isolated (pad) footing: a column laid flat, its `height` its thickness.
    Footing(Column),
    Beam(Run),
    StripFooting(Run),
    Pipe(Run),
    Duct(Run),
    Conduit(Run),
    CableTray(Run),
    Wire(Run),
    DownConductor(Run),
    GroundConductor(Run),
    Cable(Run),
    /// A reinforcing bar in a concrete element, bent along its points.
    Rebar(Rebar),
    Component(Component),
    Stair(Stair),
    Ramp(Ramp),
    Railing(Railing),
    Roof(Roof),
    Text(Note),
    /// An annotation family placed in a sheet or a flat view; of Revit's Annotation Symbols.
    Annotation(Annotation),
    /// A table, a legend or a numbered note block: an annotation of a sheet or a view.
    Table(crate::table::Table),
    /// A detail line: drawn in one view, in a line style; of the Lines category, as Revit's.
    #[serde(rename = "line")]
    DetailLine(DetailLine),
    /// A filled region: a sketch's outlines in one view, filled as its type says; of Revit's Filled Region.
    #[serde(rename = "region")]
    FilledRegion(FilledRegion),
    /// A detail group placed in one view: its type's lines, regions and notes, moved and turned; of Revit's Detail Groups.
    #[serde(rename = "detailgroup")]
    DetailGroup(DetailGroup),
    /// A model group placed on a level: its members model elements, held to its type; of Revit's Model Groups.
    #[serde(rename = "modelgroup")]
    ModelGroup(ModelGroup),
    /// A detail group repeated along a line in one view; of Revit's Repeating Detail.
    #[serde(rename = "repeatingdetail")]
    RepeatingDetail(RepeatingDetail),
    Spot(Spot),
    #[serde(rename = "northarrow")]
    NorthArrow(NorthArrow),
    Schedule(Schedule),
    View3D(View3D),
    PlanView(PlanView),
    /// A detail view: a fragment of a plan, section or elevation, at its own scale (`detail_view`).
    #[serde(rename = "detail")]
    DetailView(DetailView),
    Link(Link),
    /// A scan placed in the model.
    PointCloud(PointCloud),
    /// A CAD drawing placed in the model.
    CadImport(CadImport),
    /// A picture placed in a plan.
    Image(PlacedImage),
    /// An electrical circuit: devices on a distribution board, behind one breaker.
    Circuit(crate::electrical::Circuit),
    /// A distribution board's load schedule, a view of its own.
    PanelSchedule(crate::panel_schedule::PanelSchedule),
    /// A reinforced member's detail drawing, a view of its own that goes on a sheet: its bars' sets tagged, its sections and its
    /// steel list, drawn from the member and its bars as they are ([`crate::rebar_detail`]).
    RebarDetail(crate::rebar_detail::RebarDetail),
    /// The project's information (Revit's Project Information): one in a project at most.
    #[serde(rename = "project")]
    ProjectInfo(crate::project_info::ProjectInfo),
    /// A framing member: one stud, plate, joist or rafter placed in the model.
    #[serde(rename = "structuralframing")]
    FramingMember(FramingMember),
    /// A framing system: the owner of a set of framing members.
    #[serde(rename = "framingsystem")]
    FramingSystem(FramingSystem),
}

impl Element {
    /// Its own values of parameters: the project's, and a component's family's.
    pub fn params(&self) -> Option<&BTreeMap<String, serde_json::Value>> {
        match self {
            Element::Wall(Wall { params, .. })
            | Element::Floor(Floor { params, .. })
            | Element::Ceiling(Ceiling { params, .. })
            | Element::Roof(Roof { params, .. })
            | Element::Mass(Mass { params, .. })
            | Element::Toposolid(Toposolid { params, .. })
            | Element::Door(Opening { params, .. })
            | Element::Window(Opening { params, .. })
            | Element::Room(Room { params, .. })
            | Element::Column(Column { params, .. })
            | Element::StructuralColumn(Column { params, .. })
            | Element::Footing(Column { params, .. })
            | run_arm!(Run { params, .. })
            | Element::Component(Component { params, .. })
            | Element::Annotation(Annotation { params, .. })
            | Element::Stair(Stair { params, .. })
            | Element::Ramp(Ramp { params, .. })
            | Element::Railing(Railing { params, .. })
            | Element::FramingMember(FramingMember { params, .. })
            | Element::ProjectInfo(crate::project_info::ProjectInfo { params, .. }) => Some(params),
            _ => None,
        }
    }

    /// Its own values of parameters, to change.
    pub fn params_mut(&mut self) -> Option<&mut BTreeMap<String, serde_json::Value>> {
        match self {
            Element::Wall(Wall { params, .. })
            | Element::Floor(Floor { params, .. })
            | Element::Ceiling(Ceiling { params, .. })
            | Element::Roof(Roof { params, .. })
            | Element::Mass(Mass { params, .. })
            | Element::Toposolid(Toposolid { params, .. })
            | Element::Door(Opening { params, .. })
            | Element::Window(Opening { params, .. })
            | Element::Room(Room { params, .. })
            | Element::Column(Column { params, .. })
            | Element::StructuralColumn(Column { params, .. })
            | Element::Footing(Column { params, .. })
            | run_arm!(Run { params, .. })
            | Element::Component(Component { params, .. })
            | Element::Annotation(Annotation { params, .. })
            | Element::Stair(Stair { params, .. })
            | Element::Ramp(Ramp { params, .. })
            | Element::Railing(Railing { params, .. })
            | Element::FramingMember(FramingMember { params, .. })
            | Element::ProjectInfo(crate::project_info::ProjectInfo { params, .. }) => Some(params),
            _ => None,
        }
    }

    /// Every element it points at, by GUID, each given to `f`, which may put another in its place: its levels, its
    /// host, what it measures or is attached to, its view, its sheet, the elements its graphics override, and the mass a
    /// mark in its `params` names.
    pub fn refs_mut(&mut self, f: &mut dyn FnMut(&mut Guid)) {
        visit_refs!(self, f, mut);
        if let Some(params) = self.params_mut() {
            crate::massing::refs_mut(params, f);
        }
        if let Some(g) = graphics::graphics_mut(self) {
            // Its keys: taken out, each given to `f`, and put back.
            g.elements = std::mem::take(&mut g.elements)
                .into_iter()
                .map(|(mut k, v)| {
                    f(&mut k);
                    (k, v)
                })
                .collect();
        }
    }

    /// The shape another program drew it in, where it is of a kind that may carry one and does ([`ImportedShape`]).
    pub fn imported(&self) -> Option<&ImportedShape> {
        match self {
            Element::Wall(w) => w.imported.as_ref(),
            Element::Floor(f) => f.imported.as_ref(),
            Element::Roof(r) => r.imported.as_ref(),
            Element::Ceiling(c) => c.imported.as_ref(),
            Element::Column(c) | Element::StructuralColumn(c) => c.imported.as_ref(),
            Element::Beam(r) | Element::Pipe(r) | Element::Duct(r) | Element::CableTray(r) => r.imported.as_ref(),
            _ => None,
        }
    }

    /// Where its imported shape is held, for a kind that may carry one: a wall, a floor, a roof, a ceiling, a column, a
    /// structural column, a beam, a pipe, a duct or a cable tray. None for any other kind.
    pub fn imported_mut(&mut self) -> Option<&mut Option<ImportedShape>> {
        match self {
            Element::Wall(w) => Some(&mut w.imported),
            Element::Floor(f) => Some(&mut f.imported),
            Element::Roof(r) => Some(&mut r.imported),
            Element::Ceiling(c) => Some(&mut c.imported),
            Element::Column(c) | Element::StructuralColumn(c) => Some(&mut c.imported),
            Element::Beam(r) | Element::Pipe(r) | Element::Duct(r) | Element::CableTray(r) => Some(&mut r.imported),
            _ => None,
        }
    }

    /// Every element it points at, by GUID, as [`Element::refs_mut`] gives them.
    pub fn refs(&self) -> Vec<Guid> {
        let mut out = Vec::new();
        let mut f = |g: &Guid| out.push(*g);
        visit_refs!(self, &mut f,);
        if let Some(params) = self.params() {
            out.extend(crate::massing::refs(params));
        }
        if let Some(g) = graphics::graphics_of_element(self) {
            out.extend(g.elements.keys());
        }
        out
    }

    /// Whether it points at any element of `set`: [`Element::refs`] without making the list.
    pub fn refers_to(&self, set: &BTreeSet<Guid>) -> bool {
        let mut hit = false;
        let mut f = |g: &Guid| hit = hit || set.contains(g);
        visit_refs!(self, &mut f,);
        hit || self.params().is_some_and(|p| crate::massing::refs(p).iter().any(|g| set.contains(g)))
            || graphics::graphics_of_element(self).is_some_and(|g| g.elements.keys().any(|k| set.contains(k)))
    }

    /// The family a component or a family's door or window is of, and its type.
    pub fn family(&self) -> Option<(&str, &str)> {
        match self {
            Element::Component(c) => Some((&c.family, &c.type_name)),
            Element::Annotation(a) => Some((&a.family, &a.type_name)),
            Element::Door(o) | Element::Window(o) => o.family.as_deref().map(|f| (f, o.type_name.as_str())),
            _ => None,
        }
    }

    /// The run a beam or a strip footing is, whatever its category.
    pub fn run(&self) -> Option<&Run> {
        match self {
            run_arm!(r) => Some(r),
            _ => None,
        }
    }

    /// A run of `category` as an element: a beam, a strip footing. None for a category that has no runs.
    pub fn of_run(category: &str, r: Run) -> Option<Element> {
        match category {
            "beam" => Some(Element::Beam(r)),
            "stripfooting" => Some(Element::StripFooting(r)),
            "pipe" => Some(Element::Pipe(r)),
            "duct" => Some(Element::Duct(r)),
            "conduit" => Some(Element::Conduit(r)),
            "cabletray" => Some(Element::CableTray(r)),
            "wire" => Some(Element::Wire(r)),
            "downconductor" => Some(Element::DownConductor(r)),
            "groundconductor" => Some(Element::GroundConductor(r)),
            "cable" => Some(Element::Cable(r)),
            _ => None,
        }
    }

    /// The run to change.
    pub fn run_mut(&mut self) -> Option<&mut Run> {
        match self {
            run_arm!(r) => Some(r),
            _ => None,
        }
    }

    /// The column an architectural column, a structural one or an isolated footing is, whatever its category.
    pub fn column(&self) -> Option<&Column> {
        match self {
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => Some(c),
            _ => None,
        }
    }

    /// The column to change.
    pub fn column_mut(&mut self) -> Option<&mut Column> {
        match self {
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => Some(c),
            _ => None,
        }
    }

    /// The kind of family a door or a window is of.
    pub fn hosted_category(&self) -> Option<crate::family::Category> {
        match self {
            Element::Door(_) => Some(crate::family::Category::Door),
            Element::Window(_) => Some(crate::family::Category::Window),
            _ => None,
        }
    }

    /// The name of its family, to change.
    pub fn family_mut(&mut self) -> Option<&mut String> {
        match self {
            Element::Component(c) => Some(&mut c.family),
            Element::Annotation(a) => Some(&mut a.family),
            Element::Door(o) | Element::Window(o) => o.family.as_mut(),
            _ => None,
        }
    }

    pub fn category(&self) -> &'static str {
        match self {
            Element::Text(_) => "text",
            Element::Annotation(_) => "annotation",
            Element::Table(_) => "table",
            Element::DetailLine(_) => "line",
            Element::FilledRegion(_) => "region",
            Element::DetailGroup(_) => "detailgroup",
            Element::ModelGroup(_) => "modelgroup",
            Element::RepeatingDetail(_) => "repeatingdetail",
            Element::Spot(sp) if sp.coordinate => "spotcoordinate",
            Element::Spot(_) => "spot",
            Element::NorthArrow(_) => "northarrow",
            Element::Link(_) => "link",
            Element::PointCloud(_) => "pointcloud",
            Element::CadImport(_) => "cadimport",
            Element::Image(_) => "image",
            Element::ProjectInfo(_) => crate::project_info::CATEGORY,
            Element::Schedule(_) => "schedule",
            Element::View3D(_) => "view3d",
            Element::PlanView(_) => "planview",
            Element::DetailView(_) => "detail",
            Element::Level(_) => "level",
            Element::Grid(_) => "grid",
            Element::RefPlane(_) => "refplane",
            Element::Wall(_) => "wall",
            Element::Floor(_) => "floor",
            Element::Ceiling(_) => "ceiling",
            Element::Shaft(_) => "shaft",
            Element::Mass(_) => "mass",
            Element::Toposolid(_) => "toposolid",
            Element::Door(_) => "door",
            Element::Window(_) => "window",
            Element::Room(_) => "room",
            Element::RoomSeparator(_) => "roomseparator",
            Element::PropertyLine(_) => "propertyline",
            Element::Rebar(_) => "rebar",
            Element::Dimension(_) => "dimension",
            Element::Dimension3D(_) => "dimension3d",
            Element::Tag(_) => "tag",
            Element::Circuit(_) => "circuit",
            Element::PanelSchedule(_) => "panelschedule",
            Element::RebarDetail(_) => "rebardetail",
            Element::Section(_) => "section",
            Element::Elevation(_) => "elevation",
            Element::Sheet(_) => "sheet",
            Element::Viewport(_) => "viewport",
            Element::Column(_) => "column",
            Element::StructuralColumn(_) => "structuralcolumn",
            Element::Footing(_) => "footing",
            Element::Beam(_) => "beam",
            Element::StripFooting(_) => "stripfooting",
            Element::Pipe(_) => "pipe",
            Element::Duct(_) => "duct",
            Element::Conduit(_) => "conduit",
            Element::CableTray(_) => "cabletray",
            Element::Wire(_) => "wire",
            Element::DownConductor(_) => "downconductor",
            Element::GroundConductor(_) => "groundconductor",
            Element::Cable(_) => "cable",
            Element::Component(_) => "component",
            Element::Stair(_) => "stair",
            Element::Ramp(_) => "ramp",
            Element::Railing(_) => "railing",
            Element::Roof(_) => "roof",
            Element::FramingMember(_) => "structuralframing",
            Element::FramingSystem(_) => "framingsystem",
        }
    }
}

/// A wall type: how thick its walls are and, a compound one, its layers from the exterior side in,
/// which make up that thickness. Its core runs from its first structure layer to its last (all of
/// it, without one).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallType {
    pub thickness: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    /// A curtain wall's pattern: its panels and mullions make it up, and its `thickness` is theirs, worked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curtain: Option<crate::curtain::CurtainLayout>,
    /// Its framing type (`types.framing`): every wall of it is framed, its studs, plates and headers worked out from the wall
    /// ([`crate::framing`]) in the layer marked `framed`, which is kept as thick as the framing type's `depth`. None, not framed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<String>,
}

/// A floor type: how thick its floors are and, a compound one, its layers from the top down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorType {
    pub thickness: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    /// Its framing type (`types.framing`): every floor of it is framed, its joists, rims and trimmers worked out from the
    /// floor in the layer marked `framed`, else the thickest structure layer. None, not framed; a floor's own `framing` overrides it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<String>,
}

/// A room type: the floor and the ceiling its rooms have of their own, each a type of the project's and its distance from
/// the room's level (a floor's top, a ceiling's underside); without either, its rooms have none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomType {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub floor_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<String>,
    #[serde(default = "ceiling_height", skip_serializing_if = "is_ceiling_height")]
    pub ceiling_offset: f64,
    /// The colour its rooms are filled with on plans, and their spaces' bodies styled in in IFC; none, no fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
}

impl Default for RoomType {
    /// No floor and no ceiling; one given it starts at the usual ceiling height.
    fn default() -> Self {
        RoomType { floor: None, floor_offset: 0.0, ceiling: None, ceiling_offset: CEILING_HEIGHT, colour: None }
    }
}

impl RoomType {
    /// The type of its floor or its ceiling, and how far from the level.
    pub fn finish(&self, part: Part) -> Option<(&str, f64)> {
        match part {
            Part::Floor => self.floor.as_deref().map(|t| (t, self.floor_offset)),
            Part::Ceiling => self.ceiling.as_deref().map(|t| (t, self.ceiling_offset)),
        }
    }

    /// Whether its rooms have a floor or a ceiling of their own.
    pub fn finishes(&self) -> bool {
        self.floor.is_some() || self.ceiling.is_some()
    }
}

fn ceiling_height() -> f64 {
    CEILING_HEIGHT
}

fn is_ceiling_height(x: &f64) -> bool {
    *x == CEILING_HEIGHT
}

/// A stair type: what a stair is built of. With a `waist`, a slab that thick under its steps, sloping with them, and
/// under its landings (a monolithic stair); with none, treads `tread_thickness` thick standing free, with risers
/// `riser_thickness` thick between them (0: open risers) and a stringer `stringer_width` by `stringer_depth` down each
/// side (0: none, the treads cantilevered). `nosing` is how far a tread reaches out over the one below. A stair of no type
/// is solid down to its level.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairType {
    #[serde(default)]
    pub waist: f64,
    #[serde(default)]
    pub tread_thickness: f64,
    #[serde(default)]
    pub riser_thickness: f64,
    #[serde(default)]
    pub nosing: f64,
    #[serde(default)]
    pub stringer_width: f64,
    #[serde(default)]
    pub stringer_depth: f64,
    /// The dimension rules its stairs are held to, each a least and a most that is on or off: one that is on takes
    /// over from the project's building code for stairs of this type.
    #[serde(default, skip_serializing_if = "TypeRules::is_empty")]
    pub rules: TypeRules,
    /// How its stairs show in plan: on the level below them, on their own level and on the level above.
    #[serde(default, skip_serializing_if = "PlanShows::is_usual")]
    pub plan: PlanShows,
    /// Whether its plans number its treads, from the foot of each storey up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub numbers: bool,
    /// The line style of what shows of them in plan and of what is hidden, by name; none (or a style the project no
    /// longer has) for its Medium Lines and its Hidden Lines.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line_visible: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line_hidden: String,
    /// The fill pattern of the part of them shown in full lines, by name; none for no fill.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fill: String,
    /// A monolithic stair's step profile: square, or with its riser slanted back under the tread's front edge by
    /// `nosing`.
    #[serde(default, skip_serializing_if = "StepProfile::is_square")]
    pub profile: StepProfile,
    /// Whether its stairs begin with a tread level with the floor before their first riser (else, as they start, with
    /// the riser), and whether they end with a tread level with the floor above after their last riser.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_tread: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub end_tread: bool,
    /// A stringer down the middle under the treads (a carriage), `carriage_width` by `carriage_depth`; 0, none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub carriage_width: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub carriage_depth: f64,
    /// A spiral stair's post at its centre, this across; 0, none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub post: f64,
    /// What its structure is made of, by material name; none for the usual grey.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// Finishes laid over the structure: a cover `tread_cover` thick on each tread and landing, standing out
    /// `cover_nosing` past the riser's cover at the front, and a cover `riser_cover` thick on each riser's face; past a
    /// side with no stringer, the tread's cover stands out `cover_side`. A riser is measured from finish to finish, so
    /// the structure sits `tread_cover` lower. Of `cover_material`, none for the structure's.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tread_cover: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub riser_cover: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cover_nosing: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cover_side: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cover_material: String,
    /// What carries its treads: one slab, stringers down the sides, a stringer down the middle, or nothing (treads fixed
    /// in a wall). None, as a type made before it was a choice: read from its sizes (a `waist`, a slab; stringers' sizes,
    /// stringers; …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub construction: Option<Construction>,
    /// Whether a stair carried on stringers has them round its landings' free edges too, so a landing is framed as its
    /// flights are; else a landing stands on its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub landing_stringers: bool,
    /// The shape of the tread finish's front edge, seen from the side.
    #[serde(default, skip_serializing_if = "FinishProfile::is_square")]
    pub finish_profile: FinishProfile,
    /// In plan: the head at the top of the walk line, the mark at its foot, and the break mark where the cut plane
    /// passes.
    #[serde(default, skip_serializing_if = "ArrowHead::is_usual")]
    pub arrow: ArrowHead,
    #[serde(default, skip_serializing_if = "WalkStart::is_usual")]
    pub walk_start: WalkStart,
    #[serde(default, skip_serializing_if = "CutMark::is_usual")]
    pub cut_mark: CutMark,
    /// Whether the walk line rounds its corners at a landing, as Archicad's Rounded; else it turns them square.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub walk_rounded: bool,
}

/// What carries a stair's treads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Construction {
    /// One slab under the steps and landings, cast in place (`waist` thick, 150 if none is given).
    #[default]
    Monolithic,
    /// Treads between a stringer down each side (`stringer_width` by `stringer_depth`).
    Stringers,
    /// Treads on one stringer down the middle (`carriage_width` by `carriage_depth`).
    Carriage,
    /// Treads standing on their own, fixed in the wall beside them.
    Treads,
}

impl Construction {
    pub const ALL: [Construction; 4] = [Construction::Monolithic, Construction::Stringers, Construction::Carriage, Construction::Treads];
}

/// The front edge of a tread's finish, seen from the side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishProfile {
    /// Square.
    #[default]
    Square,
    /// Its top edge rounded, half the finish's thickness across.
    Rounded,
    /// Its top edge cut at 45°, half the finish's thickness.
    Chamfered,
    /// Round from top to bottom, a half circle as thick as the finish.
    Bullnose,
}

impl FinishProfile {
    pub const ALL: [FinishProfile; 4] = [FinishProfile::Square, FinishProfile::Rounded, FinishProfile::Chamfered, FinishProfile::Bullnose];
    pub fn is_square(&self) -> bool {
        *self == FinishProfile::Square
    }

    /// How far in from the front edge the profile is at height `f` of the finish, 0 at its underside and 1 at its top, as a
    /// share of the finish's thickness: 0 where the edge is square.
    pub fn inset(self, f: f64) -> f64 {
        let f = f.clamp(0.0, 1.0);
        match self {
            FinishProfile::Square => 0.0,
            FinishProfile::Rounded => {
                // A quarter circle of radius one half at the top.
                let y = (f - 0.5).max(0.0);
                0.5 - (0.25 - y * y).max(0.0).sqrt()
            }
            FinishProfile::Chamfered => (f - 0.5).max(0.0),
            FinishProfile::Bullnose => {
                let y = f - 0.5;
                0.5 - (0.25 - y * y).max(0.0).sqrt()
            }
        }
    }
}

/// The head at the top of a stair's walk line in plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrowHead {
    /// A filled triangle.
    #[default]
    Filled,
    /// Two strokes, open.
    Open,
    /// A triangle drawn in outline.
    Hollow,
    /// A stroke across the line's end.
    Tick,
    /// No head.
    None,
}

impl ArrowHead {
    pub const ALL: [ArrowHead; 5] = [ArrowHead::Filled, ArrowHead::Open, ArrowHead::Hollow, ArrowHead::Tick, ArrowHead::None];
    pub fn is_usual(&self) -> bool {
        *self == ArrowHead::Filled
    }
}

/// The mark at the foot of a stair's walk line in plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkStart {
    /// Nothing.
    #[default]
    None,
    /// A filled dot.
    Dot,
    /// A small circle.
    Circle,
}

impl WalkStart {
    pub const ALL: [WalkStart; 3] = [WalkStart::None, WalkStart::Dot, WalkStart::Circle];
    pub fn is_usual(&self) -> bool {
        *self == WalkStart::None
    }
}

/// The mark across a stair in plan where the cut plane passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutMark {
    /// One slanted line with a zigzag in its middle.
    #[default]
    Zigzag,
    /// Two slanted lines, parallel, a little apart.
    Double,
    /// One straight slanted line.
    Straight,
    /// One slanted line with a curve in its middle.
    Wave,
}

impl CutMark {
    pub const ALL: [CutMark; 4] = [CutMark::Zigzag, CutMark::Double, CutMark::Straight, CutMark::Wave];
    pub fn is_usual(&self) -> bool {
        *self == CutMark::Zigzag
    }
}

impl StairType {
    /// What carries its treads: as it says, else as its sizes say.
    pub fn built(&self) -> Construction {
        self.construction.unwrap_or(if self.waist > 0.0 {
            Construction::Monolithic
        } else if self.stringer_width > 0.0 && self.stringer_depth > 0.0 {
            Construction::Stringers
        } else if self.carriage_width > 0.0 && self.carriage_depth > 0.0 {
            Construction::Carriage
        } else {
            Construction::Treads
        })
    }

    /// Whether it is one slab under its steps.
    pub fn monolithic(&self) -> bool {
        self.built() == Construction::Monolithic
    }

    /// How thick its slab is, square to the slope: its `waist`, 150 where a monolithic type gives none; 0, no slab.
    pub fn slab(&self) -> f64 {
        if !self.monolithic() {
            0.0
        } else if self.waist > 0.0 {
            self.waist
        } else {
            150.0
        }
    }

    /// How thick a free-standing tread is: its `tread_thickness`, 50 where it gives none.
    pub fn tread(&self) -> f64 {
        if self.tread_thickness > 0.0 { self.tread_thickness } else { 50.0 }
    }

    /// Its side stringers' width and depth, where it has them (50 by 300 where it gives no size).
    pub fn side_stringers(&self) -> Option<(f64, f64)> {
        let sized = self.stringer_width > 0.0 && self.stringer_depth > 0.0;
        (self.built() == Construction::Stringers).then_some(if sized { (self.stringer_width, self.stringer_depth) } else { (50.0, 300.0) })
    }

    /// Its stringer down the middle's width and depth, where it has one: a carriage's own (100 by 250 where it gives no
    /// size), or one under a stair on side stringers that sizes it.
    pub fn centre_stringer(&self) -> Option<(f64, f64)> {
        let sized = self.carriage_width > 0.0 && self.carriage_depth > 0.0;
        match self.built() {
            Construction::Carriage => Some(if sized { (self.carriage_width, self.carriage_depth) } else { (100.0, 250.0) }),
            Construction::Stringers if sized => Some((self.carriage_width, self.carriage_depth)),
            _ => None,
        }
    }
}

/// The profile of a monolithic stair's steps, seen from the side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepProfile {
    /// A riser straight up, the tread square on it.
    #[default]
    Square,
    /// The riser leaning back from the tread's front edge to its foot, `nosing` behind it.
    Slanted,
}

impl StepProfile {
    pub fn is_square(&self) -> bool {
        *self == StepProfile::Square
    }
}

/// A stair type's dimension rules: each a number where the rule is on, none where the project's building code decides
/// (or, for a rule no code has, nothing is asked). Lengths in mm; `ratio` is the tread over the riser, `sum` the tread and
/// the riser together, `pitch` the slope in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub riser_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub riser_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub going_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub going_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sum_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sum_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk_offset_min: Option<f64>,
}

impl TypeRules {
    pub fn is_empty(&self) -> bool {
        *self == TypeRules::default()
    }

    /// Each rule that is on, by name.
    pub fn each(&self) -> [(&'static str, Option<f64>); 14] {
        [
            ("riser_min", self.riser_min),
            ("riser_max", self.riser_max),
            ("going_min", self.going_min),
            ("going_max", self.going_max),
            ("step_min", self.step_min),
            ("step_max", self.step_max),
            ("ratio_min", self.ratio_min),
            ("ratio_max", self.ratio_max),
            ("sum_min", self.sum_min),
            ("sum_max", self.sum_max),
            ("pitch_min", self.pitch_min),
            ("pitch_max", self.pitch_max),
            ("landing_min", self.landing_min),
            ("walk_offset_min", self.walk_offset_min),
        ]
    }
}

/// How a stair shows in a plan, each side of its break mark: what is under the mark and what is over it drawn in full
/// lines (visible), in hidden lines, or left out; with the mark or without.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanShow {
    /// With the break mark: visible under it, hidden over it.
    #[default]
    BreakVisibleHidden,
    /// No break mark: all of it visible.
    NoBreakVisible,
    /// Under the break mark only, visible.
    BelowVisible,
    /// Over the break mark only, visible.
    AboveVisible,
    /// No break mark: all of it hidden.
    NoBreakHidden,
    /// Over the break mark only, hidden.
    AboveHidden,
    /// Under the break mark only, hidden.
    BelowHidden,
    /// With the break mark: all of it visible.
    BreakAllVisible,
    /// With the break mark: hidden under it, visible over it.
    BreakHiddenVisible,
    /// Not on that plan.
    NotShown,
}

/// How a part of a stair, under its break mark or over it, is drawn in plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanPart {
    /// In full lines (visible).
    Full,
    /// In hidden lines.
    Hidden,
    /// Left out.
    Out,
}

impl PlanShow {
    /// Every way, in the order Archicad's list has them, not shown last.
    pub const ALL: [PlanShow; 10] = [
        PlanShow::BreakVisibleHidden,
        PlanShow::NoBreakVisible,
        PlanShow::BelowVisible,
        PlanShow::AboveVisible,
        PlanShow::NoBreakHidden,
        PlanShow::AboveHidden,
        PlanShow::BelowHidden,
        PlanShow::BreakAllVisible,
        PlanShow::BreakHiddenVisible,
        PlanShow::NotShown,
    ];

    /// What it draws: what is under the break mark, what is over it, and whether the mark is drawn; none for not shown.
    pub fn look(self) -> Option<(PlanPart, PlanPart, bool)> {
        use PlanPart::{Full, Hidden, Out};
        Some(match self {
            PlanShow::BreakVisibleHidden => (Full, Hidden, true),
            PlanShow::NoBreakVisible => (Full, Full, false),
            PlanShow::BelowVisible => (Full, Out, true),
            PlanShow::AboveVisible => (Out, Full, true),
            PlanShow::NoBreakHidden => (Hidden, Hidden, false),
            PlanShow::AboveHidden => (Out, Hidden, true),
            PlanShow::BelowHidden => (Hidden, Out, true),
            PlanShow::BreakAllVisible => (Full, Full, true),
            PlanShow::BreakHiddenVisible => (Hidden, Full, true),
            PlanShow::NotShown => return None,
        })
    }
}

/// How a stair type's stairs show on the plan of the level below the one they stand on, of their own level, and of the
/// level they climb to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanShows {
    #[serde(default = "PlanShows::usual_below")]
    pub below: PlanShow,
    #[serde(default)]
    pub same: PlanShow,
    #[serde(default = "PlanShows::usual_above")]
    pub above: PlanShow,
}

impl Default for PlanShows {
    fn default() -> PlanShows {
        PlanShows { below: PlanShow::NotShown, same: PlanShow::BreakVisibleHidden, above: PlanShow::NoBreakVisible }
    }
}

impl PlanShows {
    fn usual_below() -> PlanShow {
        PlanShow::NotShown
    }

    fn usual_above() -> PlanShow {
        PlanShow::NoBreakVisible
    }

    pub fn is_usual(&self) -> bool {
        *self == PlanShows::default()
    }
}

/// The stair types a project starts with.
pub fn stair_types() -> BTreeMap<String, StairType> {
    let open = StairType { tread_thickness: 50.0, nosing: 20.0, ..StairType::default() };
    let built = |c: Construction| Some(c);
    BTreeMap::from([
        ("Monolithic 150mm".to_string(), StairType { waist: 150.0, construction: built(Construction::Monolithic), ..StairType::default() }),
        (
            "Stringers - Open Risers".to_string(),
            StairType { stringer_width: 50.0, stringer_depth: 300.0, construction: built(Construction::Stringers), ..open.clone() },
        ),
        (
            "Stringers - Closed Risers".to_string(),
            StairType {
                riser_thickness: 25.0,
                stringer_width: 50.0,
                stringer_depth: 300.0,
                construction: built(Construction::Stringers),
                ..open.clone()
            },
        ),
        (
            "Centre Stringer".to_string(),
            StairType { carriage_width: 120.0, carriage_depth: 250.0, construction: built(Construction::Carriage), ..open.clone() },
        ),
        (
            "Cantilevered Treads".to_string(),
            StairType { tread_thickness: 80.0, construction: built(Construction::Treads), ..StairType::default() },
        ),
    ])
}

/// A ramp type: what its ramps are built of and how plans draw them. `Solid` ones are solid down to their level, of
/// `material` (else its first layer's); the others a slab `thickness` thick under their top, of its `layers` from the top
/// down. In plan, as a stair type's: how they show on the level below, their own and the level above, the line styles of
/// what shows and what is hidden, the fill of what shows, the walk line's head and foot, and the break mark.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RampType {
    pub thickness: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solid: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    #[serde(default, skip_serializing_if = "PlanShows::is_usual")]
    pub plan: PlanShows,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line_visible: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line_hidden: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fill: String,
    #[serde(default, skip_serializing_if = "ArrowHead::is_usual")]
    pub arrow: ArrowHead,
    #[serde(default, skip_serializing_if = "WalkStart::is_usual")]
    pub walk_start: WalkStart,
    #[serde(default, skip_serializing_if = "CutMark::is_usual")]
    pub cut_mark: CutMark,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub walk_rounded: bool,
}

impl Default for RampType {
    fn default() -> RampType {
        RampType {
            thickness: 200.0,
            layers: Vec::new(),
            solid: false,
            material: String::new(),
            plan: PlanShows::default(),
            line_visible: String::new(),
            line_hidden: String::new(),
            fill: String::new(),
            arrow: ArrowHead::default(),
            walk_start: WalkStart::default(),
            cut_mark: CutMark::default(),
            walk_rounded: false,
        }
    }
}

/// The ramp type a new ramp gets when none is named.
pub const RAMP_TYPE: &str = "Ramp - 200mm";

/// The ramp types a project starts with: a slab 200 thick under the slope, and one solid to its level.
pub fn ramp_types() -> BTreeMap<String, RampType> {
    BTreeMap::from([
        (RAMP_TYPE.to_string(), RampType::default()),
        ("Ramp - Solid".to_string(), RampType { solid: true, ..RampType::default() }),
    ])
}

/// A railing type: its rails, its posts and balusters, and a panel between its posts (`railings.rs`). One with none of
/// these is the older kind: one 50 mm square rail `height` up and 20 mm balusters `spacing` apart (0: none). With rails,
/// `height` is worked out, the top of its highest rail, and kept so an older version draws a railing as high.
///
/// Its line is made of each part's straight line: a flight's over its nosings, a landing's level, a floor's at its slope.
/// Where its hosts' height jumps (a flight starting a riser above its landing) its rails connect as `transition` says:
/// joined, the higher line running on at its slope until it meets the lower (where the step is at most `extra`); else
/// the higher overhanging the lower by `extension`. Its plans show
/// it as `plan` says, in `line_visible` and `line_hidden` (none: Medium Lines and Hidden Lines).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailingType {
    pub height: f64,
    #[serde(default)]
    pub spacing: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rails: Vec<RailPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub posts: Vec<PostPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<PanelPart>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub transition: Transition,
    #[serde(default = "RailingType::usual_extra", skip_serializing_if = "RailingType::is_usual_extra")]
    pub extra: f64,
    #[serde(default = "RailingType::usual_extension", skip_serializing_if = "RailingType::is_usual_extension")]
    pub extension: f64,
    #[serde(default = "railing_plan", skip_serializing_if = "is_railing_plan")]
    pub plan: PlanShows,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line_visible: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line_hidden: String,
}

/// How railings show in plan unless their type says otherwise: on their own level and the level above, as stairs do.
fn railing_plan() -> PlanShows {
    PlanShows::default()
}

fn is_railing_plan(p: &PlanShows) -> bool {
    *p == railing_plan()
}

impl RailingType {
    fn usual_extra() -> f64 {
        200.0
    }

    fn is_usual_extra(x: &f64) -> bool {
        *x == Self::usual_extra()
    }

    fn usual_extension() -> f64 {
        50.0
    }

    fn is_usual_extension(x: &f64) -> bool {
        *x == Self::usual_extension()
    }
}

/// The light grey of the starter railings, RAL 7035.
const RAILING_GREY: &str = "RAL 7035 Light grey";

/// The starter railings, in light grey steel: a stick railing (a top rail, a rail 150 up and balusters on it, a post every
/// third tread) and a glass panel railing between the same posts, each 1000 high.
fn starter_railings(m: &mut Model, language: Language) {
    let grey = [197, 199, 196];
    let paint = Material {
        color: grey,
        cut: Pattern::Solid,
        surface: Pattern::Solid,
        cut_color: Some(grey),
        surface_color: Some(grey),
        ..Material::default()
    };
    m.materials.entry(RAILING_GREY.into()).or_insert(paint);
    let rail = |name: &str, size: f64, height: f64, extend: f64| RailPart {
        name: name.into(),
        width: size,
        depth: size,
        height,
        extend_start: extend,
        extend_end: extend,
        material: RAILING_GREY.into(),
        ..RailPart::default()
    };
    let top = || rail("Top Rail", 50.0, 1000.0, 100.0);
    let post = || PostPart {
        name: "Post".into(),
        kind: PostKind::Post,
        width: 60.0,
        depth: 60.0,
        spacing: 1200.0,
        steps: 3,
        top: Some("Top Rail".into()),
        material: RAILING_GREY.into(),
        ..PostPart::default()
    };
    let baluster = PostPart {
        name: "Baluster".into(),
        kind: PostKind::Baluster,
        width: 20.0,
        depth: 20.0,
        spacing: 120.0,
        bottom_offset: 150.0,
        top: Some("Top Rail".into()),
        material: RAILING_GREY.into(),
        ..PostPart::default()
    };
    let stick = RailingType {
        height: 1000.0,
        spacing: 120.0,
        rails: vec![top(), rail("Rail", 40.0, 150.0, 0.0)],
        posts: vec![baluster, post()],
        ..RailingType::default()
    };
    let panel = PanelPart {
        thickness: 12.0,
        bottom: 100.0,
        top: Some("Top Rail".into()),
        top_gap: 20.0,
        side_gap: 20.0,
        material: language.word("Glass").into(),
        ..PanelPart::default()
    };
    let glass = RailingType {
        height: 1000.0,
        spacing: 120.0,
        rails: vec![top()],
        posts: vec![post()],
        panel: Some(panel),
        ..RailingType::default()
    };
    m.types.railing.insert("Stick Railing - 1000mm".into(), stick);
    m.types.railing.insert("Panel Railing - 1000mm".into(), glass);
}

impl Default for RailingType {
    fn default() -> RailingType {
        RailingType {
            height: 0.0,
            spacing: 0.0,
            rails: Vec::new(),
            posts: Vec::new(),
            panel: None,
            transition: Transition::default(),
            extra: RailingType::usual_extra(),
            extension: RailingType::usual_extension(),
            plan: railing_plan(),
            line_visible: String::new(),
            line_hidden: String::new(),
        }
    }
}

/// The section of a rail, a post or a baluster.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartShape {
    #[default]
    Rectangle,
    Circle,
}

/// A rail along a railing: `name`d, so posts and balusters can stand on it or go up to it; its section `width` across
/// and `depth` high (a circle's diameter is its width); its top `height` over what the railing runs along, `offset` mm
/// to the left of the railing's line, going along it; of `material` ("" for the railing's grey).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailPart {
    pub name: String,
    #[serde(default)]
    pub shape: PartShape,
    pub width: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub depth: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// The radius it is rounded by where its slope changes, and where it turns a corner in plan (0: sharp, mitred).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bend: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub corner: f64,
    /// How far it runs on past the railing's start and past its end, level, the way the line goes there.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub extend_start: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub extend_end: f64,
    /// Its values of the project's type parameters for rails (`railingrail`), by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

/// How a railing's line goes from a landing up to a flight that starts a riser above it (or down from one): climbing to
/// it on a slope, or a gooseneck, level to the riser and then straight up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transition {
    /// Joined: climbing on a slope from one height to the other.
    #[default]
    #[serde(alias = "slope")]
    Continuous,
    /// Level to the step, straight up or down there.
    Gooseneck,
    /// Not joined: each rail ends there, the higher running on over the lower.
    Separate,
}

/// Where balusters stand in a bay: spread evenly over it, or their spacing apart from its start, round its middle or
/// from its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placing {
    #[default]
    Spread,
    Start,
    Centre,
    End,
}

/// What an upright stands on: a post always on the host, a baluster wherever its `bottom` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PostKind {
    #[default]
    Post,
    Baluster,
}

/// Uprights along a railing. Posts stand on the host at its ends and corners and at most `spacing` apart between (0: at
/// ends and corners only); balusters stand between the posts (or along the whole railing, without posts), at most
/// `spacing` apart. Each from `bottom` (a rail's top, by name; none, the host) `bottom_offset` up, to `top` (a rail's
/// underside, by name; none, the railing's top) `top_offset` up; its section as a rail's, `offset` to the left.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostPart {
    pub name: String,
    #[serde(default)]
    pub kind: PostKind,
    #[serde(default)]
    pub shape: PartShape,
    pub width: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub depth: f64,
    #[serde(default)]
    pub spacing: f64,
    /// On a stair, a post on every `steps`th step instead (0: off), counted again from each post.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub steps: u32,
    /// No post at the railing's start and end (a post only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_ends: bool,
    /// No post where a landing starts, turns and ends (a post only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_landings: bool,
    /// A post on the first and last step of each flight too (a post only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flight_ends: bool,
    /// A baluster's place in each bay: how the row of them is placed, moved `shift` along; with `single`, one of them
    /// only, `shift` from the bay's start, its middle or its end (spread: its middle).
    #[serde(default, skip_serializing_if = "is_default")]
    pub justify: Placing,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shift: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bottom_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top_offset: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// Its values of the project's type parameters for its category (`railingpost` or `railingbaluster`), by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

/// A panel in each bay between posts (along the whole railing, without posts): `thickness` thick, `offset` to the left of
/// the line; from `bottom` mm over the host to `top` (a rail's underside, by name; none, the railing's top) less
/// `top_gap`, and `side_gap` in from each post's face.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelPart {
    pub thickness: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bottom: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top_gap: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub side_gap: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// Its values of the project's type parameters for panels (`railingpanel`), by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

/// A ceiling type: how thick, and with `grid`, square tiles that wide, which its reflected ceiling
/// plan draws; a compound one, its layers from the top down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CeilingType {
    pub thickness: f64,
    #[serde(default)]
    pub grid: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
}

/// A column type: `width` by `depth`, or round, `width` across. A structural column's may have a steel section in that
/// box (`profiles.rs`), its width along the column's angle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnType {
    pub width: f64,
    pub depth: f64,
    #[serde(default)]
    pub round: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
}

/// A run's type: a section `width` across by `depth` deep, or round, `width` across; made of `material` (one of the
/// library's, or none). A beam's may have a steel section in that box (`profiles.rs`), its x across and its y up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunType {
    pub width: f64,
    pub depth: f64,
    #[serde(default)]
    pub round: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
    /// Measured usable section, independently of the drawn outside dimensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_section: Option<crate::carrier_fill::ClearSection>,
}

/// The categories whose elements are runs, as `Element::run` returns them.
pub const RUN_CATEGORIES: [&str; 10] =
    ["beam", "stripfooting", "pipe", "duct", "conduit", "cabletray", "wire", "downconductor", "groundconductor", "cable"];

/// A roof type: how thick its roofs are across their slope and, a compound one, its layers from
/// the top down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofType {
    pub thickness: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    /// Its framing type (`types.framing`): every roof of it is framed, its rafters, ridge boards and trimmers worked out from
    /// the roof in the layer marked `framed`, else the thickest structure layer. None, not framed; a roof's own `framing` overrides it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<String>,
}

/// A door or window type. `sill` is a window's default sill height; `operation`, how it opens, where it's said.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningType {
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub sill: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Operation>,
}

/// How a door's or a window's leaves open, as IFC's door operation types name them; which jamb a
/// leaf is hinged on, or slides or folds toward, is the opening's `flip_hand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    /// One leaf, hinged on a jamb.
    Swing,
    /// Two leaves, each hinged on its jamb, meeting in the middle.
    DoubleSwing,
    /// A leaf sliding along the wall, past a fixed one or the wall itself: a porta de correr.
    Sliding,
    /// Two leaves sliding apart from the middle.
    DoubleSliding,
    /// Leaves folding toward a jamb.
    Folding,
    /// Nothing opens.
    Fixed,
    /// Hinged horizontal panels run up and overhead on tracks.
    Sectional,
    /// A curtain winds onto a coil above the opening.
    Roller,
}

/// What a door or a window can turn over: a swing door's hinge (`hand`) and the side it opens to (`facing`), a
/// window's face (`facing`). Computed from its operation, so it is no rule of the model's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flips {
    pub hand: bool,
    pub facing: bool,
}

impl Flips {
    /// Whether it can be flipped at all.
    pub fn any(self) -> bool {
        self.hand || self.facing
    }
}

impl Operation {
    pub const ALL: [Operation; 8] = [
        Operation::Swing,
        Operation::DoubleSwing,
        Operation::Sliding,
        Operation::DoubleSliding,
        Operation::Folding,
        Operation::Fixed,
        Operation::Sectional,
        Operation::Roller,
    ];

    /// Its name, as files and commands spell it.
    pub fn name(self) -> &'static str {
        match self {
            Operation::Swing => "swing",
            Operation::DoubleSwing => "double-swing",
            Operation::Sliding => "sliding",
            Operation::DoubleSliding => "double-sliding",
            Operation::Folding => "folding",
            Operation::Fixed => "fixed",
            Operation::Sectional => "sectional",
            Operation::Roller => "roller",
        }
    }

    /// Its name in English, as schedules head it; `Language::word` says it in another language.
    pub fn label(self) -> &'static str {
        match self {
            Operation::Swing => msg!("Swing"),
            Operation::DoubleSwing => msg!("Double Swing"),
            Operation::Sliding => msg!("Sliding"),
            Operation::DoubleSliding => msg!("Double Sliding"),
            Operation::Folding => msg!("Folding"),
            Operation::Fixed => msg!("Fixed"),
            Operation::Sectional => msg!("Sectional"),
            Operation::Roller => msg!("Roller"),
        }
    }

    pub fn parse(name: &str) -> Option<Operation> {
        Operation::ALL.into_iter().find(|o| o.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Project-owned industrial door types have generated panels and equipment.
    pub fn industrial(self) -> bool {
        matches!(self, Operation::Sectional | Operation::Roller)
    }

    /// IFC4 has no sectional-door enumeration, so the user-defined operation carries its meaning.
    pub fn ifc_door_user(self) -> Option<&'static str> {
        (self == Operation::Sectional).then_some("SECTIONAL")
    }

    /// A door's `IfcDoorTypeOperationEnum`, its leaf to the right with `right`; a door that says
    /// nothing swings, as BIMCraft's always have.
    pub fn ifc_door(op: Option<Operation>, right: bool) -> &'static str {
        let side = |left: &'static str, to_right: &'static str| if right { to_right } else { left };
        match op.unwrap_or(Operation::Swing) {
            Operation::Swing => side(".SINGLE_SWING_LEFT.", ".SINGLE_SWING_RIGHT."),
            Operation::DoubleSwing => ".DOUBLE_DOOR_SINGLE_SWING.",
            Operation::Sliding => side(".SLIDING_TO_LEFT.", ".SLIDING_TO_RIGHT."),
            Operation::DoubleSliding => ".DOUBLE_DOOR_SLIDING.",
            Operation::Folding => side(".FOLDING_TO_LEFT.", ".FOLDING_TO_RIGHT."),
            Operation::Fixed => ".NOTDEFINED.",
            Operation::Sectional => ".USERDEFINED.",
            Operation::Roller => ".ROLLINGUP.",
        }
    }

    /// A door's operation and whether its leaf is to the right, from `IfcDoorTypeOperationEnum` (IFC4) or
    /// `IfcDoorStyleOperationEnum` (IFC2x3), as the file spells it, with or without its dots.
    pub fn from_ifc_door(e: &str) -> Option<(Operation, bool)> {
        let e = e.trim_matches('.');
        let right = e.ends_with("RIGHT");
        let op = match e {
            "SINGLE_SWING_LEFT" | "SINGLE_SWING_RIGHT" | "SWING_FIXED_LEFT" | "SWING_FIXED_RIGHT" => Operation::Swing,
            "DOUBLE_SWING_LEFT" | "DOUBLE_SWING_RIGHT" => Operation::Swing,
            "DOUBLE_DOOR_SINGLE_SWING"
            | "DOUBLE_DOOR_DOUBLE_SWING"
            | "DOUBLE_DOOR_SINGLE_SWING_OPPOSITE_LEFT"
            | "DOUBLE_DOOR_SINGLE_SWING_OPPOSITE_RIGHT" => Operation::DoubleSwing,
            "SLIDING_TO_LEFT" | "SLIDING_TO_RIGHT" => Operation::Sliding,
            "DOUBLE_DOOR_SLIDING" => Operation::DoubleSliding,
            "FOLDING_TO_LEFT" | "FOLDING_TO_RIGHT" | "DOUBLE_DOOR_FOLDING" => Operation::Folding,
            "ROLLINGUP" => Operation::Roller,
            _ => return None,
        };
        Some((op, right))
    }

    /// Read an IFC4 custom operation as well as the standard operation enumeration.
    pub fn from_ifc_door_with_user(e: &str, user: Option<&str>) -> Option<(Operation, bool)> {
        if e.trim_matches('.') == "USERDEFINED" && user.is_some_and(|u| u.trim().eq_ignore_ascii_case("SECTIONAL")) {
            Some((Operation::Sectional, false))
        } else {
            Self::from_ifc_door(e)
        }
    }

    /// A window's `IfcWindowTypePartitioningEnum`: two panels side by side where two leaves meet, else one.
    pub fn ifc_window_partitioning(op: Option<Operation>) -> &'static str {
        match op {
            Some(Operation::DoubleSwing | Operation::Sliding | Operation::DoubleSliding) => ".DOUBLE_PANEL_VERTICAL.",
            _ => ".SINGLE_PANEL.",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Types {
    pub wall: BTreeMap<String, WallType>,
    pub floor: BTreeMap<String, FloorType>,
    pub door: BTreeMap<String, OpeningType>,
    pub window: BTreeMap<String, OpeningType>,
    #[serde(default)]
    pub column: BTreeMap<String, ColumnType>,
    #[serde(default)]
    pub roof: BTreeMap<String, RoofType>,
    #[serde(default)]
    pub ceiling: BTreeMap<String, CeilingType>,
    #[serde(default)]
    pub railing: BTreeMap<String, RailingType>,
    /// The toposolid types: the layers each is made of, and so how thick it is (its layers' total, as Revit's Default
    /// Thickness), from the top down.
    #[serde(default)]
    pub toposolid: BTreeMap<String, FloorType>,
    /// Room types: what floor and ceiling a room has of its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub room: BTreeMap<String, RoomType>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stair: BTreeMap<String, StairType>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ramp: BTreeMap<String, RampType>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub structural_column: BTreeMap<String, ColumnType>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub footing: BTreeMap<String, ColumnType>,
    /// The types of the runs, by category, then name: `runs["beam"]["Beam 200 x 500"]`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runs: BTreeMap<String, BTreeMap<String, RunType>>,
    /// The types of the Generic Panel system family, what fills a curtain wall's cells.
    #[serde(default)]
    pub curtain_panel: BTreeMap<String, crate::curtain::CurtainPanelType>,
    /// The types of the mullion system families, what runs along a curtain wall's grid lines.
    #[serde(default)]
    pub mullion: BTreeMap<String, crate::curtain::MullionType>,
    /// The types of the Corner Mullion system family, what stands where two curtain walls meet.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub corner_mullion: BTreeMap<String, crate::curtain::MullionType>,
    /// Framing types: how a framed wall's studs, plates and headers go. A new project has none; `frame` makes one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub framing: BTreeMap<String, crate::framing::FramingType>,
    /// Framing System types: the kind, the rule and the section of each role's members.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub framing_system: BTreeMap<String, FramingSystemType>,
}

/// What a project parameter holds: text, a number, a length (mm), or yes or no.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParameterKind {
    #[default]
    Text,
    Number,
    Length,
    YesNo,
    /// A whole number.
    Integer,
    /// In m², as a schedule's areas are.
    Area,
    /// In m³.
    Volume,
    /// In degrees.
    Angle,
}

/// Whose value a project parameter is: each element's, or its type's, which every element of the type reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    Instance,
    Type,
}

impl Scope {
    fn is_instance(&self) -> bool {
        *self == Scope::Instance
    }
}

/// A project parameter, as Revit's Manage > Project Parameters makes one: a value of its kind each
/// element of its categories, or each of their types, may have of its own. There is no separate shared kind: any parameter has a GUID, and can be
/// scheduled and tagged; one from a dictionary says so in `dictionary`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectParameter {
    #[serde(default)]
    pub kind: ParameterKind,
    pub categories: Vec<String>,
    /// What it's for: Properties shows it as a tooltip.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The heading of Properties it shows under (one of Revit's groups, or the project's own); none for Project Parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<crate::family::Under>,
    /// Shown in Properties and not changed there; commands still can.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// Each element's, or its type's.
    #[serde(default, skip_serializing_if = "Scope::is_instance")]
    pub scope: Scope,
    /// Revit's Values can vary by group instance: a grouped element's value is its own in each group, set without Edit Group
    /// and never a change to the group. Off (Values are aligned per group type), it is its group type's, changed in Edit Group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vary_by_group: bool,
    /// A type parameter's values, by the GUID of the type (a library entry), so a type renamed keeps its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub type_values: BTreeMap<Guid, serde_json::Value>,
    /// The dictionary it came from, which makes it shared; a name in memory, its GUID in a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictionary: Option<String>,
    /// Other parameters' GUIDs it has been said to be, or merged from: what a file holding one of them means here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same_as: Vec<Guid>,
    /// The property set an IFC export writes each category's values in, by category: the set they came in from another
    /// program. A category it doesn't name writes them in the project's own, `Project Parameters`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sets: BTreeMap<String, String>,
    /// A classification system's codes, which IFC holds as classification references rather than properties: a text
    /// parameter whose value is an element's code in the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification: Option<Classification>,
}

/// A classification system, as IFC's `IfcClassification` names it: Uniclass, OmniClass, a national table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Classification {
    /// Its name.
    pub system: String,
    /// Its edition, where the file says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
}

/// The most project parameters a project holds.
pub const MAX_PROJECT_PARAMETERS: usize = 4096;

/// The categories project parameters are for.
pub const PARAMETER_CATEGORIES: [&str; 32] = [
    "wall",
    "floor",
    "ceiling",
    "roof",
    "toposolid",
    "door",
    "window",
    "room",
    "column",
    "component",
    "stair",
    "ramp",
    "railing",
    "railingrail",
    "railingpost",
    "railingbaluster",
    "railingpanel",
    "mass",
    "structuralcolumn",
    "footing",
    "beam",
    "stripfooting",
    "pipe",
    "duct",
    "conduit",
    "cabletray",
    "wire",
    "downconductor",
    "groundconductor",
    "cable",
    "project",
    "material",
];

impl ProjectParameter {
    /// Whether `v` is a value it holds.
    pub fn holds(&self, v: &serde_json::Value) -> bool {
        match self.kind {
            ParameterKind::Text => v.as_str().is_some_and(|t| t.chars().count() <= MAX_TEXT),
            ParameterKind::Number | ParameterKind::Length | ParameterKind::Area | ParameterKind::Volume | ParameterKind::Angle => {
                v.as_f64().is_some_and(|x| x.is_finite() && x.abs() <= MAX_COORD)
            }
            ParameterKind::Integer => v.as_f64().is_some_and(|x| x.is_finite() && x.abs() <= MAX_COORD && x.fract() == 0.0),
            ParameterKind::YesNo => v.is_boolean(),
        }
    }

    /// Whether what it says of IFC is what a file can hold: a set for each of its categories at most, named as no set
    /// BIMCraft reads into fields of its own; a classification, a text parameter's in no set, with a system named.
    fn check_ifc(&self) -> Result<(), String> {
        let named = |what: &str, v: &str| -> Result<(), String> {
            if v.trim().is_empty() || v.trim() != v {
                return Err(format!("{what} needs a name, without spaces round it"));
            }
            if v.chars().count() > MAX_TEXT {
                return Err(format!("{what} is longer than {MAX_TEXT} characters"));
            }
            Ok(())
        };
        for (c, set) in &self.sets {
            if !self.categories.contains(c) {
                return Err(format!("it has a set for {c}s, which it isn't for"));
            }
            named(&format!("the set for {c}s"), set)?;
            if !crate::ifc::foreign_set(set) {
                return Err(format!("BIMCraft reads `{set}` into fields of its own; put {c}s' values in another set"));
            }
        }
        if let Some(cl) = &self.classification {
            if self.kind != ParameterKind::Text {
                return Err("a classification's codes are text".into());
            }
            if !self.sets.is_empty() {
                return Err("a classification's codes go in IFC as references, not in a property set".into());
            }
            named("its classification system", &cl.system)?;
            if let Some(e) = &cl.edition {
                named("its classification's edition", e)?;
            }
        }
        Ok(())
    }
}

/// Where a project measures its rooms' areas and perimeters (Revit's Area and Volume Computations).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomArea {
    /// At the walls' centre lines.
    #[default]
    Centre,
    /// At the walls' finish faces: the floor inside them.
    Finish,
}

impl RoomArea {
    pub const ALL: [RoomArea; 2] = [RoomArea::Centre, RoomArea::Finish];

    pub fn name(self) -> &'static str {
        match self {
            RoomArea::Centre => "centre",
            RoomArea::Finish => "finish",
        }
    }

    pub fn parse(name: &str) -> Option<RoomArea> {
        RoomArea::ALL.into_iter().find(|a| a.name() == name)
    }

    /// As a menu names it (Revit's "At wall centerline" and "At wall finish").
    pub fn label(self) -> &'static str {
        match self {
            RoomArea::Centre => ui_msg!("At wall centre line"),
            RoomArea::Finish => ui_msg!("At wall finish"),
        }
    }

    fn is_default(&self) -> bool {
        *self == RoomArea::default()
    }
}

/// The farthest a map point of the project's origin may be from the map's own, mm: ten million kilometres, past any projected
/// coordinate reference system's.
pub const MAX_MAP: f64 = 1.0e13;

/// Where the project lies on a map, as IFC's `IfcMapConversion` to a projected coordinate reference system: a point of the
/// project at (x, y, z) mm is on the map at `eastings + scale * (x cos r - y sin r)`, `northings + scale * (x sin r + y cos r)`,
/// `height + z`, r the `rotation`: the grid's scale is in plan only, heights stay true. It is the project's active site
/// (`coordinates.rs`): a site needs no coordinate reference system, any of its numbers makes one. A file keeps it as it is;
/// the drawings and the model's own coordinates don't move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Georeference {
    /// The map's coordinate reference system by its name, as IFC's `IfcProjectedCRS` names it (an EPSG code: `EPSG:31983`);
    /// empty, a local grid with none named.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub crs: String,
    /// What else IFC says of it, where the file did: a description, its geodetic and vertical datums, map projection and zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geodetic_datum: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_datum: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_projection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_zone: Option<String>,
    /// The map point of the project's origin, mm: its eastings, northings and height.
    #[serde(default)]
    pub eastings: f64,
    #[serde(default)]
    pub northings: f64,
    #[serde(default)]
    pub height: f64,
    /// How far the project's x axis is turned from the map's east, degrees counterclockwise.
    #[serde(default)]
    pub rotation: f64,
    /// A distance on the map over the same distance in the project, both in mm: 1, or the grid's scale factor.
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

impl Default for Georeference {
    fn default() -> Georeference {
        crate::coordinates::NONE.clone()
    }
}

impl Georeference {
    /// What's wrong with it, if anything: its texts too long, a number not finite or out of range.
    pub fn check(&self) -> Result<(), String> {
        let texts = [
            ("crs", Some(&self.crs)),
            ("description", self.description.as_ref()),
            ("geodetic_datum", self.geodetic_datum.as_ref()),
            ("vertical_datum", self.vertical_datum.as_ref()),
            ("map_projection", self.map_projection.as_ref()),
            ("map_zone", self.map_zone.as_ref()),
        ];
        for (what, t) in texts {
            if t.is_some_and(|t| t.chars().count() > MAX_TEXT || t.contains(['\n', '\r'])) {
                return Err(format!("`{what}` is one line of up to {MAX_TEXT} characters"));
            }
        }
        for (what, v) in [("eastings", self.eastings), ("northings", self.northings), ("height", self.height)] {
            if !(v.is_finite() && v.abs() <= MAX_MAP) {
                return Err(format!("`{what}` must be a finite length within {MAX_MAP} mm of the map's origin, not {v}"));
            }
        }
        if !(self.rotation.is_finite() && self.rotation.abs() <= 360.0) {
            return Err(format!("`rotation` is degrees, -360 to 360, not {}", self.rotation));
        }
        if !(self.scale.is_finite() && (1e-6..=1e6).contains(&self.scale)) {
            return Err(format!(
                "`scale` is a distance on the map over the same in the project, above zero (1e-6 to 1e6), not {}",
                self.scale
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// Which version of the file this is: [`FORMAT`] when written; none, a file from before GUIDs.
    #[serde(default)]
    pub format: u32,
    pub name: String,
    /// Seeds the IFC GlobalIds, so every export of this model keeps them.
    pub uid: u64,
    /// How lengths and areas are shown and typed; the model itself is in millimetres.
    #[serde(default)]
    pub units: Units,
    /// How many places after the point lengths show in those units (`Units::decimals` says which are allowed); none, the
    /// fewest, which drawings have always shown. Inches and feet-inches show sixteenths and leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// The signs its drawings and fields write throughout the project; none, each kind of value keeps its own (spot
    /// elevations `+3.600` and `±0.000`, level labels and fields unsigned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signs: Option<crate::dims::Signs>,
    /// How many places before the point lengths round to, in the project's units: 1 to the nearest 10, 2 to 100, 3 to 1000;
    /// none, not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounding: Option<u8>,
    /// The units each other kind of value is shown in; none, what its length units imply.
    #[serde(default, skip_serializing_if = "crate::units::DisplayUnits::is_default")]
    pub display: crate::units::DisplayUnits,
    /// What its drawings say, and the names commands give.
    #[serde(default)]
    pub language: Language,
    /// Where room areas are measured: at the walls' centre lines, or at their finish faces.
    #[serde(default, skip_serializing_if = "RoomArea::is_default")]
    pub room_area: RoomArea,
    /// How far toward the paper halftone draws what it lightens, percent (1 to 100): Visibility/Graphics' Halftone, a link, and
    /// what a plan sees between its view range's bottom and its view depth (the underlay). Revit's Halftone/Underlay.
    #[serde(default = "crate::graphics::default_halftone", skip_serializing_if = "crate::graphics::is_default_halftone")]
    pub halftone: u8,
    pub next_id: Id,
    pub types: Shared<Types>,
    /// What layers are made of, by name.
    #[serde(default)]
    pub materials: Shared<BTreeMap<String, Material>>,
    /// The pictures its materials' textures are made of, by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, Picture>,
    /// The PDFs' pages its images place, drawn as lines and fills: by the id of the picture of each in `images`, which an
    /// older version, leaving this out of a file, shows instead.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pdfs: BTreeMap<String, crate::pdf_in::PdfDoc>,
    /// The scans its point clouds place, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "crate::cloud::deserialize_scans")]
    pub clouds: BTreeMap<String, Cloud>,
    /// The CAD drawings its imports place, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "crate::cad::deserialize_cads")]
    pub cads: BTreeMap<String, Cad>,
    /// Its families, by name: what components place.
    #[serde(default)]
    pub families: Shared<BTreeMap<String, Family>>,
    /// Its project parameters, by name: values each element of their categories may have.
    #[serde(default)]
    pub parameters: BTreeMap<String, ProjectParameter>,
    /// The dictionaries its parameters came from, by name: where each was and the version it was at.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dictionaries: BTreeMap<String, crate::parameters::DictionaryRef>,
    /// What the files imported call categories, each to one of ours or, none, left out: asked once.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameter_map: BTreeMap<String, Option<String>>,
    /// The classification tables it holds and the parameters they fill ([`crate::classification`]).
    #[serde(default, skip_serializing_if = "crate::classification::Classification::is_empty")]
    pub classification: crate::classification::Classification,
    /// Its view filters, by name: categories and rules that pick elements out for views to hide
    /// or draw another way.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub view_filters: BTreeMap<String, ViewFilter>,
    /// Its view templates, by name: settings views follow.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub view_templates: BTreeMap<String, ViewTemplate>,
    /// Its phases, in order: what an element is made in, and may be taken down in, a later one.
    #[serde(default = "phasing::default_phases", skip_serializing_if = "phasing::is_default_phases")]
    pub phases: Vec<String>,
    /// How a view's phase filter shows each status of what's in its phase, by name.
    #[serde(default = "phasing::default_filters", skip_serializing_if = "phasing::is_default_filters")]
    pub phase_filters: BTreeMap<String, PhaseFilter>,
    /// What each status is drawn as where a phase filter says overridden.
    #[serde(default = "phasing::default_overrides", skip_serializing_if = "phasing::is_default_overrides")]
    pub phase_overrides: BTreeMap<Status, graphics::Override>,
    /// Its sets of design options, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub option_sets: BTreeMap<String, OptionSet>,
    /// What its pens draw on paper (Manage > Line Weights), once set; until then, what a project in its units starts with
    /// ([`Model::line_weights`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_weights: Option<crate::pen::LineWeights>,
    /// What technical standard (NBR, ISO, ANSI, EU, JIS, or one of the project's) drawing conventions follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<crate::standards::StandardRef>,
    /// The technical standards of the project's own, by name: complete definitions that commands edit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub standards: BTreeMap<String, crate::standards::StandardDefinition>,
    /// Whether the project adopts the standard's Dimension & Annotations: its dimension type, level head and spot elevation, with
    /// every dimension, level and spot elevation in it and no other such type given to one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopt_dimension_types: bool,
    /// Its building codes: the code it chose for each discipline, the amendments over it and the rules it changed, its
    /// own codes, and its site's numbers (`codes.rs`, Manage > Building Codes).
    #[serde(default, skip_serializing_if = "crate::codes::Codes::is_empty")]
    pub codes: crate::shared::Shared<crate::codes::Codes>,
    /// The building code as #386's files named it, its rules changed and its own codes: read, and taken into `codes`
    /// by [`Model::migrate`]; never written.
    #[serde(default, skip_serializing)]
    pub building_code: Option<String>,
    #[serde(default, skip_serializing)]
    pub stair_rules: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing)]
    pub building_codes: Vec<crate::codes::BuildingCode>,
    /// The pens each model category draws in, cut and in projection (Manage > Object Styles), by category: only those it
    /// has set apart from what a project starts with ([`Model::object_style`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub object_styles: BTreeMap<String, crate::styles::ObjectStyle>,
    /// Its line patterns, by name: graphic segments along a centerline, mm on paper.
    #[serde(default = "lines::default_patterns")]
    pub line_patterns: BTreeMap<String, LinePattern>,
    /// Its line styles, by name: a pen, a colour and a pattern, what detail lines draw in.
    #[serde(default = "lines::default_styles")]
    pub line_styles: BTreeMap<String, LineStyle>,
    /// Its fill patterns, by name: families of lines, drafting (mm on paper) or model (mm in the building); none, solid.
    #[serde(default = "fills::default_patterns")]
    pub fill_patterns: BTreeMap<String, FillPattern>,
    /// Its filled region types, by name: a foreground and a background pattern and their colours, masking or not.
    #[serde(default = "fills::default_region_types")]
    pub region_types: BTreeMap<String, FilledRegionType>,
    /// Its text types, by name: the font, size and lettering of the notes of each.
    #[serde(default = "crate::text::default_types")]
    pub text_types: BTreeMap<String, crate::text::TextType>,
    /// Its dimension types, by name: how the dimensions of each draw and letter their numbers.
    #[serde(default = "crate::dims::types")]
    pub dimension_types: BTreeMap<String, crate::dims::DimensionType>,
    /// Its spot coordinate types, by name: how the spot coordinates of each draw their leader and read their point.
    #[serde(default = "crate::spots::types")]
    pub spot_coordinate_types: BTreeMap<String, crate::spots::SpotCoordinateType>,
    /// Its spot elevation types, by name: the units, precision and marker of each spot elevation's label.
    #[serde(default = "crate::elevation_types::spot_types")]
    pub spot_elevation_types: BTreeMap<String, crate::elevation_types::SpotElevationType>,
    /// Its level types, by name: how each level's label reads its height and draws its marker.
    #[serde(default = "crate::elevation_types::level_types")]
    pub level_types: BTreeMap<String, crate::elevation_types::LevelType>,
    /// Its section types, by name: the marks, heading and numbering of each.
    #[serde(default = "crate::headings::section_types")]
    pub section_types: BTreeMap<String, crate::headings::SectionType>,
    /// Its elevation types, by name: the mark, heading and numbering of each.
    #[serde(default = "crate::headings::elevation_types")]
    pub elevation_types: BTreeMap<String, crate::headings::ElevationType>,
    /// Its grid types, by name: how the grids of each draw and letter their names in their bubbles.
    #[serde(default = "crate::grids::default_types")]
    pub grid_types: BTreeMap<String, crate::grids::GridType>,
    /// Its detail group types, by name: the members each one placed holds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub detail_groups: BTreeMap<String, crate::groups::GroupType>,
    /// Its model group types, by name: the members each one placed holds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_groups: BTreeMap<String, crate::groups::GroupType>,
    /// Its title blocks, by name: what a sheet that names one draws in its bottom right corner, and the fields it fills in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub title_blocks: BTreeMap<String, crate::titleblock::TitleBlock>,
    /// Its values of its title blocks' project fields (and of an automatic field it gives one to), by uppercase key: what
    /// every sheet's title block says for them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub title_values: BTreeMap<String, String>,
    /// Its reinforcement presets, by name: the parameters `reinforce` takes for a kind of host, kept to arm others alike.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reinforcement: BTreeMap<String, crate::reinforce::Preset>,
    /// Its print sets, by name: the views and sheets printed or exported together.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub print_sets: BTreeMap<String, crate::printset::PrintSet>,
    /// Its publishing sets, by name: print sets in folders, each written as a format, published together.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub publish_sets: BTreeMap<String, crate::publish::PublishSet>,
    /// Its electrical voltages, by name, each with the band a device may read within.
    #[serde(default = "crate::electrical::voltages")]
    pub voltages: BTreeMap<String, crate::electrical::Voltage>,
    /// Its distribution systems, by name: phases, wires and the voltages each supplies.
    #[serde(default = "crate::electrical::distribution_systems")]
    pub distribution_systems: BTreeMap<String, crate::electrical::DistributionSystem>,
    /// Its wire types, by name: material, insulation, temperature and the ampacity of each section, mm².
    #[serde(default = "crate::electrical::wire_types")]
    pub wire_types: BTreeMap<String, crate::electrical::WireType>,
    /// Where it lies on a map, where a file or the `georeference` command says: an older BIMCraft leaves it out of a file and
    /// opens the rest, so it took no `FORMAT` step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub georeference: Option<Georeference>,
    /// The GlobalIds of the IFC project, site and building it was read from, which its IFC export writes back. A project of
    /// BIMCraft's own has none and its file leaves them out, so it took no `FORMAT` step.
    #[serde(default, skip_serializing_if = "crate::ifc::SpatialGuids::is_empty")]
    pub spatial_guids: crate::ifc::SpatialGuids,
    /// The elements pinned where they are, by GUID: commands that place, draw or delete them refuse them until `unpin`. One of
    /// FORMAT 18's: a build that reads up to 17 would leave it out of a file and let them move.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pinned: BTreeSet<Guid>,
    /// The factor that counts of the load of the circuits of a classification (above 0 up to 1), applied in a board's totals and
    /// its panel schedule on top of each circuit's own; a classification with none counts whole.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub demand_factors: BTreeMap<String, f64>,
    /// Where it stands in the world: its Project Base Point, its Survey Point and its locations.
    #[serde(default, skip_serializing_if = "crate::coordinates::Coordinates::is_default")]
    pub coordinates: crate::coordinates::Coordinates,
    pub elements: Elements,
    /// The ids and GUIDs of the library: its types, materials, pictures, families, parameters, view filters and
    /// templates, phases, phase filters and design options.
    #[serde(default)]
    pub library: crate::library::Library,
    /// What the links read, by their `path`: not in a file, which holds the path alone. A link with no entry here is
    /// not loaded, and draws nothing.
    #[serde(skip)]
    pub loaded: BTreeMap<String, Arc<Model>>,
    /// What its elements point at, looked up the other way (`Model::lookup`): no part of the model, never in a file.
    #[serde(skip)]
    pub derived: crate::derived::Derived,
    /// The building codes' sections in force, as the modules read them, kept until `codes` changes.
    #[serde(skip)]
    pub code_cache: crate::codes::Cache,
}

mod geometry;
mod init_io;
mod queries;
mod validate;

/// The element a [`Model::check`] error is about: its messages about an element start with the
/// element's category and id, `door 12: …`.
pub fn culprit(error: &str) -> Option<Id> {
    let mut words = error.split_whitespace();
    words.next()?;
    words.next()?.trim_end_matches(':').parse().ok()
}

#[cfg(test)]
thread_local! {
    /// How many times this thread's [`Model::check_changed`] checked the whole model.
    pub(crate) static FALLBACKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What [`Model::check`] holds in common between elements while it goes through them.
#[derive(Default)]
struct Tally<'a> {
    level_names: BTreeSet<&'a str>,
    grid_names: BTreeSet<&'a str>,
    link_names: BTreeSet<&'a str>,
    view_names: BTreeSet<&'a str>,
    /// The schedules every project has that the project has made its own: one each.
    twins: BTreeSet<&'a str>,
    sheet_numbers: BTreeSet<&'a str>,
    /// Each view on a sheet: the sheet.
    placed: BTreeMap<Guid, Guid>,
    detail_numbers: BTreeSet<(Guid, u64)>,
    /// Openings by host wall, in the order they start along it.
    spans: BTreeMap<Guid, Vec<OpeningSpan>>,
    /// The members each view's detail groups and repeating details place.
    members_placed: BTreeMap<Guid, usize>,
    /// Whether components' shapes build, by family, type and values (as JSON).
    shapes: HashMap<crate::component_geometry::Key, Result<(), String>>,
    /// The project's information element, once seen.
    project_info: Option<Id>,
    /// Each group member: its group.
    grouped: BTreeMap<Guid, Id>,
    /// The curtain wall cells a wall stands in so far.
    panel_cells: BTreeSet<(Guid, i64, i64)>,
}

#[cfg(test)]
thread_local! {
    /// Whether [`Model::check`] goes through the elements one by one on this thread, for the tests that hold the two together.
    pub(crate) static ONE_BY_ONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(not(test))]
thread_local! {
    static ONE_BY_ONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl<'a> Tally<'a> {
    /// `other`, of the elements after these, added to this; none where the two hold what the whole may hold once.
    fn join(&mut self, other: Tally<'a>) -> Option<()> {
        fn once<'a>(into: &mut BTreeSet<&'a str>, from: BTreeSet<&'a str>) -> Option<()> {
            for n in from {
                into.insert(n).then_some(())?;
            }
            Some(())
        }
        once(&mut self.level_names, other.level_names)?;
        once(&mut self.grid_names, other.grid_names)?;
        once(&mut self.link_names, other.link_names)?;
        once(&mut self.view_names, other.view_names)?;
        once(&mut self.twins, other.twins)?;
        once(&mut self.sheet_numbers, other.sheet_numbers)?;
        for (view, sheet) in other.placed {
            self.placed.insert(view, sheet).is_none().then_some(())?;
        }
        for number in other.detail_numbers {
            self.detail_numbers.insert(number).then_some(())?;
        }
        for (view, n) in other.members_placed {
            let total = self.members_placed.entry(view).or_default();
            *total = total.saturating_add(n);
            (*total <= crate::groups::MAX_PLACED).then_some(())?;
        }
        for cell in other.panel_cells {
            self.panel_cells.insert(cell).then_some(())?;
        }
        if let Some(id) = other.project_info {
            self.project_info.replace(id).is_none().then_some(())?;
        }
        for (member, group) in other.grouped {
            self.grouped.insert(member, group).is_none().then_some(())?;
        }
        // Each wall's openings in the order they start along it, those that start together in the order of their ids: as each,
        // inserted after those that start where it does or before, leaves them.
        for (host, spans) in other.spans {
            let list = self.spans.entry(host).or_default();
            list.extend(spans);
            list.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
        }
        self.shapes.extend(other.shapes);
        Some(())
    }
}

pub(crate) fn coord(what: &str, v: f64) -> Result<(), String> {
    if v.is_finite() && v.abs() <= MAX_COORD { Ok(()) } else { Err(format!("{what}: {v} is not a usable number")) }
}

/// Whether `b` is a section box: usable numbers, and some room between its planes on each axis.
fn section_box_ok(who: &str, b: &SectionBox) -> Result<(), String> {
    for (axis, (lo, hi)) in ["x", "y", "z"].into_iter().zip(b.min.into_iter().zip(b.max)) {
        coord(&format!("{who} section box {axis}"), lo)?;
        coord(&format!("{who} section box {axis}"), hi)?;
        if hi - lo < MIN_SECTION_BOX {
            return Err(format!(
                "{who}: its section box runs from {lo} to {hi} mm in {axis}; its max is at least {MIN_SECTION_BOX} mm past its min on each axis"
            ));
        }
    }
    Ok(())
}

/// Whether `cam` is a camera a view can stand at: an eye and a target that are usable numbers, apart, so the view has a
/// direction to look in.
fn camera_ok(who: &str, cam: &ViewCamera) -> Result<(), String> {
    for (what, p) in [("eye", cam.eye), ("target", cam.target)] {
        for (axis, v) in ["x", "y", "z"].into_iter().zip(p) {
            coord(&format!("{who} camera {what} {axis}"), v)?;
        }
    }
    let across = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| a[k] - b[k]).fold(0.0, |s, d| s + d * d).sqrt();
    if across(cam.eye, cam.target) <= TOL {
        return Err(format!("{who}: its camera's eye is on its target, so it has nothing to look at; give them two points a little apart"));
    }
    Ok(())
}

/// Whether `r` is a plan's own view range that makes sense on its own ([`crate::view_range::range_ok`]).
pub(crate) fn range_ok(who: &str, r: &ViewRange) -> Result<(), String> {
    crate::view_range::range_ok(who, r, false)
}

fn size(what: &str, v: f64) -> Result<(), String> {
    coord(what, v)?;
    if v > 0.0 { Ok(()) } else { Err(format!("{what} must be above zero, got {v}")) }
}

fn point(who: &str, p: P2) -> Result<(), String> {
    coord(&format!("{who} x"), p.0)?;
    coord(&format!("{who} y"), p.1)
}

/// `n` more members placed in `view` (by a detail group or a repeating detail), of the `placed` already: an error naming
/// `who` when the view would draw more than [`crate::groups::MAX_PLACED`] of them.
fn placing(who: &str, placed: &mut BTreeMap<Guid, usize>, view: Guid, n: usize) -> Result<(), String> {
    let total = placed.entry(view).or_default();
    *total = total.saturating_add(n);
    match *total > crate::groups::MAX_PLACED {
        true => Err(format!(
            "{who}: its view would draw {total} group members (a group places each of its type's members, a repeating detail \
             once for each repeat); a view draws up to {}, so use fewer repeats or a smaller group",
            crate::groups::MAX_PLACED
        )),
        false => Ok(()),
    }
}

/// A crop region from its corner `a` to `b`: finite, and `a` south-west of `b` (in a section, below
/// and before it).
fn crop(who: &str, a: P2, b: P2) -> Result<(), String> {
    point(&format!("{who} crop"), a)?;
    point(&format!("{who} crop"), b)?;
    if a.0 < b.0 - TOL && a.1 < b.1 - TOL {
        Ok(())
    } else {
        Err(format!("{who}: a crop region runs from its south-west corner to its north-east one (in a section, bottom left to top right)"))
    }
}

/// Landings between runs, going up: each a run of two risers or more from the last and to the
/// next (on a stair of `risers`), after a whole number of them; or on a ramp, up from its foot;
/// each turning square or back.
fn landings(who: &str, landings: &[Landing], risers: Option<f64>) -> Result<(), String> {
    if landings.len() > 100 {
        return Err(format!("{who}: more than 100 landings"));
    }
    let mut last = 0.0;
    for l in landings {
        coord(&format!("{who} landing"), l.at)?;
        // Straight on, back beside the run, or any angle between a slight turn and a sharp one: past 135 degrees the
        // landing would reach far out to where the outside edges meet.
        if !(l.turn == 0.0 || l.turn.abs() == 180.0 || (5.0..=135.0).contains(&l.turn.abs())) {
            return Err(format!(
                "{who}: a landing turns 0 (straight on), 5 to 135 or -5 to -135 (left or right, 90 a square turn), or 180 or -180 \
                 (back beside the run, to its left or its right), not {}",
                l.turn
            ));
        }
        if l.winders > 0 && (risers.is_none() || l.turn == 0.0) {
            return Err(format!("{who}: winders go round a stair's turn of 90 or 180, not straight on and not on a ramp"));
        }
        if l.winders > 30 {
            return Err(format!("{who}: {} winders in one turn; 30 at most", l.winders));
        }
        coord(&format!("{who} landing width"), l.width)?;
        if l.width < 0.0 || (l.width > 0.0 && l.width < 100.0) {
            return Err(format!(
                "{who}: the run after a landing is `width` 100 mm wide or more, or 0 for as wide as the run before, not {}",
                l.width
            ));
        }
        if l.width > 0.0 && (l.winders > 0 || !matches!(l.turn.abs(), 0.0 | 90.0 | 180.0)) {
            return Err(format!(
                "{who}: the next run takes a `width` of its own after a landing that goes straight on, turns square or turns back, not on winders or at another angle"
            ));
        }
        coord(&format!("{who} landing length"), l.length)?;
        if l.length < 0.0 {
            return Err(format!("{who}: a landing's `length` is 0 (as deep as the stair is wide) or more, not {}", l.length));
        }
        if l.balance > 0 && l.winders == 0 {
            return Err(format!("{who}: `balance` runs winders into the flights beside them, and this turn has no winders"));
        }
        if l.balance > 30 {
            return Err(format!("{who}: winders balanced over {} treads of each flight; 30 at most", l.balance));
        }
        let (wound, into) = (f64::from(l.wound()), f64::from(l.balance));
        match risers {
            Some(_) if l.at.fract() != 0.0 => return Err(format!("{who}: a landing goes after a whole number of risers, not {}", l.at)),
            Some(n) if l.at - into < last + 2.0 || l.at + wound + into > n - 2.0 => {
                return Err(format!(
                    "{who}: a landing after {} risers leaves a run of fewer than 2 risers{}; each run needs 2 or more",
                    l.at,
                    if into > 0.0 { " once its winders are balanced into the flights" } else { "" }
                ));
            }
            None if l.at <= last + TOL => {
                return Err(format!("{who}: a landing {} mm up isn't above its foot or the landing before it", l.at));
            }
            _ => {}
        }
        last = l.at + wound + into;
    }
    Ok(())
}

/// `ring` counter-clockwise.
fn ccw(ring: &[P2]) -> Vec<P2> {
    if geom::area(ring) < 0.0 { ring.iter().rev().copied().collect() } else { ring.to_vec() }
}

/// What lies inside `loops` (an outline, then holes in it) and outside `holes`: the outline as it
/// is, or convex pieces once a hole cuts it: the triangles round the holes (`triangulation::constrained`); or, where that
/// refuses them or its triangles miss some of the area (a hole over or along the outline's edge), the outline cut by each
/// hole in turn, which leaves thousands of slivers round finely curved ones.
fn solid(loops: &[Vec<P2>], holes: &[Vec<P2>]) -> Vec<Vec<P2>> {
    let Some((outline, inner)) = loops.split_first() else { return Vec::new() };
    let cuts: Vec<Vec<P2>> = inner.iter().chain(holes).cloned().collect();
    if cuts.is_empty() {
        return vec![outline.clone()];
    }
    if let Ok(t) = crate::triangulation::constrained(outline, &cuts, &[], &[]) {
        let corner = |i: usize| t.points.get(i).copied().unwrap_or_default();
        let tris: Vec<Vec<P2>> = t.triangles.iter().map(|k| k.map(corner).to_vec()).collect();
        let area = |rings: &[Vec<P2>]| rings.iter().map(|r| geom::area(r).abs()).sum::<f64>();
        let whole = geom::area(outline).abs() - area(&cuts);
        if (area(&tris) - whole).abs() <= 1.0 + whole.abs() * 1e-9 {
            return tris;
        }
    }
    cuts.iter().fold(vec![outline.clone()], |parts, hole| walls::minus(&parts, hole))
}

/// A floor's shape: no more points and lines than it may have, each point finite and in range, inside the outline and in
/// no opening, none within a millimetre of another, each line's ends points or corners, no slope arrow, and the whole
/// triangulating (no line crossing another, an opening or the outline).
fn shape_ok(who: &str, f: &Floor, variable: Option<Variable>) -> Result<(), String> {
    let sh = &f.shape;
    if sh.is_empty() {
        return Ok(());
    }
    if sh.points.len() > MAX_SHAPE_POINTS || sh.lines.len() > MAX_SPLIT_LINES {
        return Err(format!("{who}: a shape has at most {MAX_SHAPE_POINTS} points and {MAX_SPLIT_LINES} split lines"));
    }
    if f.slope != 0.0 {
        return Err(format!(
            "{who}: a shaped floor takes its falls from its points, not a slope arrow too: `modify` its `slope` to 0, or `reset_shape`"
        ));
    }
    let at = |p: P2| format!("({:.0}, {:.0})", p.0, p.1);
    let near = |r: &[P2], q: P2| geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
    for x in &sh.points {
        point(&format!("{who} shape point"), x.at)?;
        if !(x.z.is_finite() && x.z.abs() <= MAX_COORD) {
            return Err(format!("{who}: the shape point at {} has a height `z` of {}: it must be a number in mm", at(x.at), x.z));
        }
        if !geom::contains(&f.boundary, x.at) && !near(&f.boundary, x.at) {
            return Err(format!("{who}: the shape point at {} is outside its outline", at(x.at)));
        }
        if f.openings.iter().any(|o| geom::contains(o, x.at) && !near(o, x.at)) {
            return Err(format!("{who}: the shape point at {} is in an opening", at(x.at)));
        }
        // The top is flat between its corners, so the variable layer is thinnest at one of them.
        if let Some(v) = variable
            && v.thickness + x.z < -0.01
        {
            let left = ((v.thickness + x.z) * 10.0).round() / 10.0;
            return Err(format!(
                "{who}: at the shape point at {} the variable layer would be {left} mm: raise the point by {} mm, or thicken the \
                 variable layer",
                at(x.at),
                -left
            ));
        }
    }
    for (k, x) in sh.points.iter().enumerate() {
        if let Some(y) = sh.points.iter().skip(k + 1).find(|y| y.at.dist(x.at) <= TOL) {
            return Err(format!(
                "{who}: the shape points at {} and {} are within a millimetre of each other: one is enough",
                at(x.at),
                at(y.at)
            ));
        }
    }
    let corners: Vec<P2> = f.boundary.iter().chain(f.openings.iter().flatten()).copied().collect();
    for l in &sh.lines {
        line(&format!("{who} split line"), l.a, l.b)?;
        let known = |q: P2| sh.points.iter().any(|x| x.at.dist(q) <= TOL) || corners.iter().any(|c| c.dist(q) <= TOL);
        if let Some(end) = [l.a, l.b].into_iter().find(|q| !known(*q)) {
            return Err(format!(
                "{who}: the split line from {} to {} ends at {}, which is no point of its shape and no corner: add a point there",
                at(l.a),
                at(l.b),
                at(end)
            ));
        }
    }
    let points: Vec<P2> = sh.points.iter().map(|x| x.at).collect();
    let lines: Vec<(P2, P2)> = sh.lines.iter().map(|l| (l.a, l.b)).collect();
    crate::triangulation::constrained(&f.boundary, &f.openings, &points, &lines).map(|_| ()).map_err(|why| {
        let why = why.replace("the line", "the split line").replace("of a hole", "of an opening").replace("a hole", "an opening");
        format!("{who}: {why}")
    })
}

/// An outline: 3 to [`MAX_POINTS`] points around some area.
/// A frozen room's kept boundary: rings of usable points, and some boundary to keep.
pub(crate) fn kept(who: &str, r: &Room) -> Result<(), String> {
    let Some(k) = &r.kept else { return Ok(()) };
    if k.centre.is_none() && k.finish.is_none() {
        return Err(format!(
            "{who}: the room is frozen but unbounded (not enclosed, or in a space another room has); a room is frozen with \
             the boundary it has, so give it one first (walls or room separation lines round it, the other room deleted or \
             parted from it), or leave it unfrozen"
        ));
    }
    for (at, g) in [("centre", &k.centre), ("finish", &k.finish)] {
        let Some(g) = g else { continue };
        if g.holes.iter().map(Vec::len).sum::<usize>().saturating_add(g.outer.len()) > MAX_POINTS {
            return Err(format!("{who}: its kept {at} boundary has more than {MAX_POINTS} points"));
        }
        boundary(&format!("{who} (room) kept {at} boundary"), &g.outer)?;
        for h in &g.holes {
            boundary(&format!("{who} (room) kept {at} island"), h)?;
        }
    }
    Ok(())
}

fn boundary(who: &str, ring: &[P2]) -> Result<(), String> {
    if ring.len() < 3 || ring.len() > MAX_POINTS {
        return Err(format!("{who}: a boundary needs 3 to {MAX_POINTS} points"));
    }
    for p in ring {
        point(who, *p)?;
    }
    if geom::area(ring).abs() <= TOL * TOL {
        return Err(format!("{who}: its boundary encloses no area"));
    }
    Ok(())
}

/// A floor's or a ceiling's openings: at most [`MAX_POINTS`] points between them, each an outline
/// inside `outline`, clear of it and of the others.
fn openings(who: &str, outline: &[P2], rings: &[Vec<P2>]) -> Result<(), String> {
    if rings.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
        return Err(format!("{who}: its openings have more than {MAX_POINTS} points between them"));
    }
    for (i, o) in rings.iter().enumerate() {
        boundary(&format!("{who} opening {i}"), o)?;
    }
    holes(who, "opening", outline, rings)
}

/// Holes in an outline (a roof's courtyards, a floor's or a ceiling's openings): each inside
/// `outline`, clear of it and of the others.
fn holes(who: &str, what: &str, outline: &[P2], rings: &[Vec<P2>]) -> Result<(), String> {
    // Whether `p` is inside `ring` (or outside it), more than TOL from its edges.
    let clear = |ring: &[P2], p: P2, inside: bool| {
        geom::contains(ring, p) == inside && geom::ring_edges(ring).all(|(a, b)| geom::dist_to_segment(p, a, b) > TOL)
    };
    let cross =
        |r: &[P2], s: &[P2]| geom::ring_edges(r).any(|(a, b)| geom::ring_edges(s).any(|(c, d)| geom::crossing(a, b, c, d).is_some()));
    for (i, c) in rings.iter().enumerate() {
        if !c.iter().all(|p| clear(outline, *p, true)) || cross(c, outline) {
            return Err(format!("{who}: {what} {i} isn't inside its outline"));
        }
        for (j, o) in rings.iter().enumerate().skip(i + 1) {
            if !c.iter().all(|p| clear(o, *p, false)) || !o.iter().all(|p| clear(c, *p, false)) || cross(c, o) {
                return Err(format!("{who}: {what}s {i} and {j} overlap"));
            }
        }
    }
    Ok(())
}

fn line(who: &str, a: P2, b: P2) -> Result<(), String> {
    point(who, a)?;
    point(who, b)?;
    if a.dist(b) > TOL { Ok(()) } else { Err(format!("{who}: too short ({} mm)", a.dist(b))) }
}

fn text(who: &str, what: &str, s: &str) -> Result<(), String> {
    if s.chars().count() <= MAX_TEXT { Ok(()) } else { Err(format!("{who}: {what} is longer than {MAX_TEXT} characters")) }
}

/// The type named `name`, or an error listing the types there are.
fn known<'a, T>(who: &str, name: &str, types: &'a BTreeMap<String, T>) -> Result<&'a T, String> {
    types.get(name).ok_or_else(|| {
        let names: Vec<&str> = types.keys().map(String::as_str).collect();
        format!("{who}: type `{name}` doesn't exist (there are: {})", names.join(", "))
    })
}

/// SplitMix64: spreads a seed over all 64 bits.
pub fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn fresh_uid() -> u64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    mix(nanos ^ u64::from(std::process::id()).rotate_left(32))
}

/// A project file's top object as [`Model::read_on_every_core`] reads it in one pass: each element's raw text by its key, and each
/// other field's raw text by its name. The last of a key said twice is the one kept, as a JSON value keeps it.
struct TopLevel<'a> {
    rest: BTreeMap<String, &'a serde_json::value::RawValue>,
    elements: Option<BTreeMap<String, &'a serde_json::value::RawValue>>,
}

impl<'de: 'a, 'a> Deserialize<'de> for TopLevel<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de: 'a, 'a> serde::de::Visitor<'de> for V<'a> {
            type Value = TopLevel<'a>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a project's object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<TopLevel<'a>, A::Error> {
                let mut top = TopLevel { rest: BTreeMap::new(), elements: None };
                while let Some(key) = map.next_key::<String>()? {
                    if key == "elements" {
                        top.elements = Some(map.next_value()?);
                    } else {
                        top.rest.insert(key, map.next_value()?);
                    }
                }
                Ok(top)
            }
        }
        d.deserialize_map(V(std::marker::PhantomData))
    }
}

/// A file from before pens (format 3 and older) as one after: each line weight of a view's, a filter's or a phase's
/// overrides (the `weight` of a `cut` or `projection` style) was pixels of a sheet's drawing, [`crate::sheet::DENSITY`] to
/// the mm, and is the pen nearest that wide on paper. A weight that isn't a number is left for reading to refuse.
fn pens_from_pixels(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::Object(o) => {
            for (k, v) in o.iter_mut() {
                if let ("cut" | "projection", Some(px)) = (k.as_str(), v.get("weight").and_then(Value::as_f64)) {
                    v["weight"] = crate::pen::Pen::nearest(px / crate::sheet::DENSITY).0.into();
                }
                pens_from_pixels(v);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(pens_from_pixels),
        _ => {}
    }
}
/// A door's or a window's place in its wall: how far along it the opening runs, the sill and the head above
/// the wall's own base, and which opening it is.
struct OpeningSpan {
    start: f64,
    end: f64,
    sill: f64,
    head: f64,
    id: Id,
}

/// A room-bounding wall's centreline segment. Only straight walls have eligible parallel-connection caps.
struct WallSegment {
    start: P2,
    end: P2,
    half: f64,
    caps: [bool; 2],
}

/// Where the line from `from` through `end` reaches the centre line of a wall that `end` lies inside (within half the wall's
/// thickness of that line), carrying on the way it points; `end` itself when it lies in no wall or is on a centre line already.
fn to_centre(from: P2, end: P2, walls: &[WallSegment]) -> P2 {
    let way = (end - from).unit();
    if !way.is_finite() {
        return end;
    }
    walls
        .iter()
        .filter(|s| s.half > 0.0 && geom::dist_to_segment(end, s.start, s.end) <= s.half + TOL)
        .filter_map(|s| {
            // Far enough to cross a wall met at a slant, short of the wall beyond it.
            let reach = 4.0 * s.half + TOL;
            geom::crossing(end, end + way * reach, s.start, s.end).map(|t| t * reach)
        })
        .min_by(f64::total_cmp)
        .map_or(end, |d| end + way * d)
}

/// A parallel separator continuing a straight wall's end can meet its cap without ever crossing its centre line.
/// Join only there, within the wall's thickness: never along its side, across a gap, or pointing back over the wall.
fn parallel_wall_end(from: P2, end: P2, walls: &[WallSegment]) -> Option<P2> {
    let way = (end - from).unit();
    walls
        .iter()
        .filter(|s| s.half > 0.0 && (s.end - s.start).unit().cross(way).abs() <= 1e-9)
        .flat_map(|s| [(s.start, s.end, s.half, s.caps[0]), (s.end, s.start, s.half, s.caps[1])])
        .filter(|&(cap, other, half, actual_cap)| {
            let inward = (other - cap).unit();
            actual_cap && inward.dot(way) > 0.0 && (end - cap).dot(inward).abs() <= TOL && end.dist(cap) <= half + TOL
        })
        .map(|(cap, _, _, _)| cap)
        .filter(|cap| end.dist(*cap) > TOL)
        .min_by(|a, b| end.dist(*a).total_cmp(&end.dist(*b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parallel_separator_does_not_treat_internal_arc_chord_ends_as_wall_caps() {
        let mut m = Model::new("Arc cap control");
        let level = m.guid(100000);
        let id = m.insert(wall(level, P2(0.0, 0.0), P2(8000.0, 0.0)));
        if let Some(Element::Wall(w)) = m.elements.get_mut(id) {
            w.arc = 90.0;
        }
        let segments = m.wall_segments(&level, None, true);
        assert!(segments.len() > 3);
        let s = &segments[1];
        let (a, b, half) = (s.start, s.end, s.half);
        let way = (b - a).unit();
        let end = b + way.perp() * half;
        assert_eq!(parallel_wall_end(end + way * 1000.0, end, &segments), None);
    }

    fn wall(level: Guid, a: P2, b: P2) -> Element {
        Element::Wall(Wall {
            params: Default::default(),
            type_name: "Generic - 200mm".into(),
            level,
            start: a,
            end: b,
            top_level: None,
            height: 3000.0,
            base_offset: 0.0,
            top_offset: 0.0,
            arc: 0.0,
            location: Location::Centre,
            attach_top: None,
            attach_base: None,
            room_bounding: true,
            join: true,
            curtain: None,
            panel_of: None,
            slant: 0.0,
            profile: Vec::new(),
            framing_edits: Vec::new(),
            imported: None,
        })
    }

    /// A 6 x 4 m box of walls on Level 1 (id 100000), returning the bottom wall's id.
    fn boxed(m: &mut Model) -> Id {
        let (a, b, c, d) = (P2(0.0, 0.0), P2(6000.0, 0.0), P2(6000.0, 4000.0), P2(0.0, 4000.0));
        let bottom = m.insert(wall(m.guid(100000), a, b));
        for (s, e) in [(b, c), (c, d), (d, a)] {
            m.insert(wall(m.guid(100000), s, e));
        }
        bottom
    }

    fn door(host: Guid, offset: f64) -> Element {
        Element::Door(Opening {
            params: Default::default(),
            family: None,
            type_name: "Single 900 x 2100".into(),
            host,
            offset,
            sill: 0.0,
            mark: String::new(),
            flip_facing: false,
            flip_hand: false,
            slanted: false,
        })
    }

    #[test]
    fn a_new_model_has_two_levels_and_checks_clean() {
        let m = Model::new("House");
        let names: Vec<&str> = m.levels().iter().map(|(_, l)| l.name.as_str()).collect();
        assert_eq!(names, ["Level 1", "Level 2"]);
        assert_eq!(m.check(), Ok(()));
    }

    #[test]
    fn walls_constrained_to_a_level_take_its_height() {
        let mut m = Model::new("t");
        let id = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        let two = m.guid(100001);
        if let Some(Element::Wall(w)) = m.elements.get_mut(id) {
            w.top_level = Some(two);
            w.base_offset = 100.0;
        }
        let w = m.wall(id).unwrap();
        assert_eq!((m.base_z(w), m.top_z(w)), (100.0, 3000.0));
    }

    #[test]
    fn plans_cut_the_walls_that_span_their_cut_plane() {
        let mut m = Model::new("t");
        let one = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        let tall = m.insert(wall(m.guid(100000), P2(0.0, 1000.0), P2(5000.0, 1000.0)));
        if let Some(Element::Wall(w)) = m.elements.get_mut(tall) {
            w.height = 6000.0;
        }
        let (one, tall) = (m.wall(one).unwrap(), m.wall(tall).unwrap());
        assert!(m.cut_by(one, 100000) && !m.cut_by(one, 100001));
        assert!(m.cut_by(tall, 100000) && m.cut_by(tall, 100001));
    }

    #[test]
    fn walls_join_where_they_meet_but_not_across_levels() {
        let mut m = Model::new("t");
        let bottom = boxed(&mut m);
        // Mitred at the corners: the outer corner where the outer faces cross.
        assert!(walls::cap(&m, bottom, false).contains(&P2(-100.0, -100.0)));
        // A partition ending mid-span on the bottom wall stops at its face.
        let t = m.insert(wall(m.guid(100000), P2(3000.0, 0.0), P2(3000.0, 4000.0)));
        assert_eq!(walls::cap(&m, t, false), [P2(3100.0, 100.0), P2(2900.0, 100.0)]);
        // A wall upstairs meeting the same corner doesn't join walls downstairs.
        let up = m.insert(wall(m.guid(100001), P2(0.0, 0.0), P2(0.0, -3000.0)));
        assert_eq!(walls::cap(&m, up, false), [P2(-100.0, 0.0), P2(100.0, 0.0)]);
    }

    #[test]
    fn components_sharing_a_shape_are_each_checked_and_the_first_that_fails_is_named() {
        use serde_json::json;
        let mut s = crate::engine::Session::new();
        let width = json!({"name": "Width", "instance": true, "value": 500});
        let form = json!({"profile": [[0, 0], ["Width", 0], ["Width", 100], [0, 100]], "to": 100});
        s.execute("family", &json!({"name": "Slab", "parameters": [width], "forms": [form], "types": {"A": {}}})).unwrap();
        for _ in 0..3 {
            s.execute("component", &json!({"family": "Slab", "at": [0, 0]})).unwrap();
        }
        s.model.check().unwrap();
        // Two with a width no profile has, the same one: each its own error, the first named.
        let ids: Vec<Id> = s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Component(_))).map(|(id, _)| *id).collect();
        let m = s.model_mut();
        for id in &ids[1..] {
            if let Some(Element::Component(c)) = m.elements.get_mut(*id) {
                c.params.insert("Width".into(), json!(-1e300));
            }
        }
        let first = m.check().unwrap_err();
        assert!(first.starts_with(&format!("component {}:", ids[1])), "{first}");
        m.elements.remove(ids[1]);
        let second = m.check().unwrap_err();
        assert!(second.starts_with(&format!("component {}:", ids[2])), "{second}");
        assert_eq!(first.split_once(':').map(|p| p.1), second.split_once(':').map(|p| p.1));
    }

    #[test]
    fn rooms_are_bounded_by_the_walls_their_level_cuts() {
        let mut m = Model::new("t");
        boxed(&mut m);
        let room = Room {
            params: Default::default(),
            level: m.guid(100000),
            point: P2(3000.0, 2000.0),
            name: "Hall".into(),
            number: "1".into(),
            ..Room::new(m.guid(100000), P2(0.0, 0.0), "", "")
        };
        assert_eq!(m.room_region(&room).map(|r| r.area()), Some(24e6));
        let upstairs = Room { level: m.guid(100001), ..room };
        assert_eq!(m.room_region(&upstairs), None, "Level 2 has no walls");
    }

    #[test]
    fn check_names_unknown_types_and_lists_the_known_ones() {
        let mut m = Model::new("t");
        let id = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        if let Some(Element::Wall(w)) = m.elements.get_mut(id) {
            w.type_name = "Brick".into();
        }
        let e = m.check().unwrap_err();
        assert!(e.contains(&format!("wall {id}")) && e.contains("Brick") && e.contains("Generic - 200mm"), "{e}");
    }

    /// A cut plane shows an opening only between its sill and its head, and through the hole its own type cuts: the one
    /// question a plan's ink and a plan's snapping both ask.
    #[test]
    fn a_cut_plane_shows_an_opening_between_its_sill_and_its_head() {
        let mut m = Model::new("t");
        let host = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        let d = m.insert(door(m.guid(host), 2500.0));
        let e = m.elements.get(d).expect("the door");
        let h = m.opening_hole(e, 1000.0).expect("the cut plane passes through it");
        assert!((h.s0 - 2050.0).abs() < 1e-6 && (h.s1 - 2950.0).abs() < 1e-6, "the hole along the wall: {:?}", (h.s0, h.s1));
        assert_eq!((h.bottom, h.top), (0.0, 2100.0), "from the level's floor to its head");
        assert!(m.opening_hole(e, 2100.0).is_none(), "its head is under the plane");
        // One lifted over the plane, as a window is: nothing of it shows at 1200, all of it at its own height.
        let mut lifted = door(m.guid(host), 4000.0);
        if let Element::Door(o) = &mut lifted {
            o.sill = 2000.0;
        }
        let w = m.insert(lifted);
        let we = m.elements.get(w).expect("the lifted one");
        assert!(m.opening_hole(we, 1200.0).is_none(), "under its sill");
        assert_eq!(m.opening_hole(we, 2100.0).map(|h| (h.bottom, h.top)), Some((2000.0, 4100.0)));
        // Only a door or a window has one.
        assert!(m.opening_hole(&wall(m.guid(100000), P2(0.0, 0.0), P2(1000.0, 0.0)), 1000.0).is_none());
    }

    #[test]
    fn check_refuses_doors_that_do_not_fit_their_wall() {
        let mut m = Model::new("t");
        let host = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        m.insert(door(m.guid(host), 300.0));
        let e = m.check().unwrap_err();
        assert!(e.contains("fit"), "{e}");
    }

    #[test]
    fn check_refuses_overlapping_openings() {
        let mut m = Model::new("t");
        let host = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        m.insert(door(m.guid(host), 1000.0));
        m.insert(door(m.guid(host), 2000.0));
        assert_eq!(m.check(), Ok(()));
        m.insert(door(m.guid(host), 2600.0));
        let e = m.check().unwrap_err();
        assert!(e.contains("overlap"), "{e}");
    }

    #[test]
    fn check_allows_openings_stacked_in_one_wall_and_still_refuses_ones_side_by_side() {
        // A wall six metres tall with a door and, over it, another: the Snowdon sample's storefront walls hold a window per
        // storey at the same place along the wall.
        let mut m = Model::new("t");
        let host = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        if let Some(Element::Wall(w)) = m.elements.get_mut(host) {
            w.height = 6000.0;
        }
        m.insert(door(m.guid(host), 1000.0));
        let mut above = door(m.guid(host), 1000.0);
        if let Element::Door(o) = &mut above {
            o.sill = 2500.0;
        }
        m.insert(above);
        assert_eq!(m.check(), Ok(()), "openings that share their place but not their height do not overlap");
        m.insert(door(m.guid(host), 1000.0));
        let e = m.check().unwrap_err();
        assert!(e.contains("overlap"), "{e}");
    }

    #[test]
    fn check_refuses_dangling_references_and_bad_numbers() {
        let mut m = Model::new("t");
        m.insert(wall(Guid::of_id(99), P2(0.0, 0.0), P2(5000.0, 0.0)));
        assert!(m.check().unwrap_err().contains("level 99 doesn't exist"));
        let mut m = Model::new("t");
        let nowhere = Guid::new();
        m.insert(wall(nowhere, P2(0.0, 0.0), P2(5000.0, 0.0)));
        assert!(m.check().unwrap_err().contains(&format!("level {nowhere} doesn't exist")));
        // An element pointing at another by its id, not its GUID, is one a command forgot to resolve.
        let mut m = Model::new("t");
        m.insert(wall(Guid::of_id(100_000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        assert!(m.check().unwrap_err().contains("points at element 100000 by its id, not its GUID"));
        m.resolve();
        assert_eq!(m.check(), Ok(()));
        let mut m = Model::new("t");
        m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(f64::NAN, 0.0)));
        assert!(m.check().is_err());
        let mut m = Model::new("t");
        m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(0.5, 0.0)));
        assert!(m.check().unwrap_err().contains("short"));
    }

    #[test]
    fn element_json_rejects_unknown_fields() {
        let ok = r#"{"category":"level","name":"Roof","elevation":6000}"#;
        assert!(serde_json::from_str::<Element>(ok).is_ok());
        let typo = r#"{"category":"level","name":"Roof","elevaton":6000}"#;
        let e = serde_json::from_str::<Element>(typo).unwrap_err().to_string();
        assert!(e.contains("elevaton"), "{e}");
    }

    #[test]
    fn new_elements_default_to_the_types_a_new_model_starts_with() {
        let mut m = Model::new("t");
        let defaults = ["wall", "floor", "door", "window"].map(|c| m.default_type(c));
        assert_eq!(defaults, [Some("Generic - 200mm"), Some("Generic - 200mm"), Some("Single 900 x 2100"), Some("Fixed 1200 x 1500")]);
        assert_eq!(m.type_names("doors"), ["Single 800 x 2100", "Single 900 x 2100"], "any case, singular or plural");
        m.types.wall.remove("Generic - 200mm");
        assert_eq!(m.default_type("wall"), Some("Exterior - 300mm"), "else the first by name");
        assert_eq!(m.default_type("room"), Some("Standard"), "the one room type, with no floor or ceiling");
        assert_eq!(m.default_type("level"), Some(crate::elevation_types::DEFAULT_LEVEL), "a level starts in its default type");
        assert_eq!(m.default_type("spot"), Some(crate::elevation_types::DEFAULT_SPOT), "a spot elevation starts in its default type");
    }

    #[test]
    fn insert_never_reuses_an_id_from_a_stale_counter() {
        let mut m = Model::new("t");
        m.next_id = 1;
        let id = m.insert(wall(m.guid(100000), P2(0.0, 0.0), P2(5000.0, 0.0)));
        assert_eq!(id, 100_002, "past the levels, and never under six digits");
    }
}
