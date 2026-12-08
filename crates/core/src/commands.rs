//! The command set: everything the CLI, scripts and MCP can do. Parameters are JSON, lengths are
//! millimetres. Commands build elements; [`Model::check`] then validates the whole model, so a
//! command only has to read its parameters carefully.

use bimcraft_i18n::{msg, ui_msg};

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::cad::{Cad, Colors};
use crate::cloud::{self, Cloud};
use crate::engine::{Command, Files, Run, Session, same_file};
use crate::favorites::{self, FamilyEntry, Favorites, MaterialEntry, TitleBlockEntry};
use crate::fills::{FillPattern, FilledRegion, FilledRegionType, Target};
use crate::geom::{self, P2};
use crate::graphics::{self, Graphics, Group, Look, Override, ViewTemplate};
use crate::language::Language;
use crate::library::Kind as LibKind;
use crate::lines::{DetailLine, LineStyle};
use crate::massing;
use crate::memory;
use crate::model::{
    Annotation, CEILING_HEIGHT, CadImport, Ceiling, CeilingType, Column, ColumnType, Component, DEFAULT_HEIGHT, DetailView, DimKind,
    Dimension, Dimension3D, Element, End, Extrusion, Face, Facing, Flips, Floor, FloorType, FramingMember, FramingRule, FramingSystem,
    Grid, Guid, HostRef, Hosted, Id, Key, Landing, Layer, LeaderKind, Level, Line, Location, MAX_COORD, MAX_POINTS, MAX_SLOPE, MAX_TEXT,
    Mass, MemberSection, Model, Note, Opening, OpeningType, Orient, PARAMETER_CATEGORIES, ParameterKind, Pattern, PatternLayer,
    Perspective, PlanView, PliesAxis, PointCloud, ProjectParameter, PropertyLine, Railing, RailingType, Ramp, Rebar, Ref3, Reference, Roof,
    RoofType, Room, RoomArea, RoomSeparator, STAIR_WIDTH, Schedule, Scope, Section, SectionBox, Shaft, Sheet, SheetOrientation, Side, Spot,
    Stair, SystemKind, TOL, Tag, Toposolid, Unbound, View3D, Viewport, Wall, WallType, heading,
};
use crate::paint;
use crate::phasing;
use crate::rebar;
use crate::sketch::{self, SketchLine};
use crate::table::{Cell, Column as TableColumn, Merge, Table as TableAnnotation, TableKind, TableStyle};
use crate::texture::{self, Kind, Picture, Texture};
use crate::units::Units;
use crate::walls::{self, Axis, Face as WallFace, stacked};
use crate::workplane::{Surface, WorkPlane};
use crate::{pdf, render, schedule, sheet, snap, stairs, view3d};

mod arch_elements;
mod bars;
mod capture;
mod carrier;
mod catalogue;
mod graphics_checks;
mod imports_topo;
mod io_session;
mod manage_styles;
mod modify_ops;
mod quantities;
mod rebar_detail;
mod structure_stairs;
mod views_params;
mod work_plane;
mod writer;
pub use arch_elements::stood_of;
#[allow(unused_imports)]
use arch_elements::*;
pub(crate) use arch_elements::{degrees, unit3};
#[allow(unused_imports)]
pub(crate) use arch_elements::{endpoint_near, reference_near};
#[cfg(test)]
pub(crate) use arch_elements::{endpoint_near_everywhere, reference_near_everywhere};
pub(crate) use graphics_checks::delete_elements;
#[allow(unused_imports)]
use graphics_checks::*;
pub use imports_topo::opening_of;
#[allow(unused_imports)]
use imports_topo::*;
#[allow(unused_imports)]
use io_session::*;
pub use io_session::{base64, read_project};
pub(crate) use io_session::{new_at, open_at, save_at};
#[allow(unused_imports)]
use manage_styles::*;
pub(crate) use manage_styles::{name_param, only, rename_entry};
#[allow(unused_imports)]
use modify_ops::*;
pub(crate) use modify_ops::{Motion, delete_ids, micron, move_by, transform, transformed};
#[allow(unused_imports)]
use structure_stairs::*;
pub use structure_stairs::{command_of, roof_footprint, run_category_of, runs_of};
pub(crate) use structure_stairs::{roof_eaves, shape_within};
#[allow(unused_imports)]
use views_params::*;
pub(crate) use views_params::{colour, family_reload, parameter};

type R = Result<Value, String>;

const fn edit(id: &'static str, label: &'static str, aliases: &'static [&'static str], params: &'static str, run: Run) -> Command {
    Command { id, label, aliases, params, run, undoable: true, menu: None, files: Files::None }
}

/// A command that is no undo step: it only reads, or replaces the whole project.
const fn other(id: &'static str, label: &'static str, params: &'static str, run: Run) -> Command {
    Command { id, label, aliases: &[], params, run, undoable: false, menu: None, files: Files::None }
}

/// An [`edit`] that touches the disk.
const fn edit_files(
    id: &'static str,
    label: &'static str,
    aliases: &'static [&'static str],
    params: &'static str,
    run: Run,
    files: Files,
) -> Command {
    Command { id, label, aliases, params, run, undoable: true, menu: None, files }
}

/// An [`other`] that touches the disk.
const fn other_files(id: &'static str, label: &'static str, params: &'static str, run: Run, files: Files) -> Command {
    Command { id, label, aliases: &[], params, run, undoable: false, menu: None, files }
}

pub static ALL: &[Command] = &[
    edit(
        "pick_new_host",
        ui_msg!("Pick New Host"),
        &[],
        "{id, wall, offset} move one existing door/window to another ordinary straight wall, by id or GUID; offset is its insertion point in mm from the target wall's start (the opening centre for a default family origin). Keeps identity, mark, family/type, instance parameters, sill and hand/facing relative to the target wall's interior/exterior faces. Walls must share a level and base elevation. Pinned openings, curved/slanted/profiled/curtain hosts and group contexts are refused. One undo step; invalid fit changes nothing",
        pick_new_host,
    ),
    other(
        "adaptive_capture",
        ui_msg!("Capture Adaptive Context"),
        "{sources:[{id,host:{type:frame,point}|{type:face|edge|vertex,...}}]} ordered project references captured as full world frames, with persistent source identities; a snapshot, not a live constraint",
        adaptive_capture,
    ),
    edit(
        "adaptive_place",
        ui_msg!("Place Adaptive Instances"),
        &[],
        "{family,type?,placements:[{adaptive:{frames,context?,bindings?},at?:[x,y],level?,angle?,offset?,params?}]} batch placement, up to 1000 instances, in one undo step. The frames are the project's (as adaptive_capture gives them): each instance builds on them wherever it stands, holding them in its own axes; `at` defaults to the first frame's point",
        adaptive_place,
    ),
    edit(
        "adaptive_move",
        ui_msg!("Move Adaptive Point"),
        &[],
        "{id, number, to: [x,y,z]} adaptive point `number` of adaptive component `id` moved to project point `to`, its axes kept: \
         what dragging its grip does",
        adaptive_move,
    ),
    other(
        "adaptive_evaluate",
        ui_msg!("Evaluate Adaptive Placement"),
        "{id} evaluate an adaptive component, returning exact local placement, ordered dependencies, valid geometry and diagnostics for replay",
        adaptive_evaluate,
    ),
    other_files(
        "new",
        ui_msg!("New"),
        "{name?, language?: en|pt|es|sv|cs|fr|de|nl|it|pl|vi, file?, path?, overwrite?, discard_current?} an empty project with Level 1 \
         (0) and Level 2 (3000), named in its language (Nível 1, Nível 2 in Portuguese; Nivel 1, Nivel 2 in Spanish; Nivå 1, Nivå 2 in \
         Swedish; Niveau 1, Niveau 2 in Dutch; Tầng 1, Tầng 2 in Vietnamese). With `file` the project is written there at once and \
         becomes the session's own: an existing file is refused unless `overwrite: true`, and the current project is saved to its \
         own file first when it has unsaved changes (one that has never been saved is refused unless `discard_current: true`)",
        new,
        Files::Conditional,
    ),
    other_files(
        "open",
        ui_msg!("Open"),
        "{path, as_template?, discard_current?} a .bimc project (and the .bimcraft of earlier versions), or an .ifc read into a new one, as \
         large as the memory the machine has free allows (8 times a project's size, 14 times an IFC's; without the apps' meter, under 256 \
         and 512 MiB) (its `elements` by category, `generic` the components of IFC classes BIMCraft has no element for, `skipped` what was \
         left out and why). The current project is saved to its own file first when it has unsaved changes (one that has never been \
         saved is refused unless `discard_current: true`), and the reply says where in `saved_current`. A .bimt template, or any \
         project with `as_template: true`, is read and let go: its content is a new project with no file, so `save` needs a `path` and \
         never writes over the template; the reply says `template: true`",
        open,
        Files::Read,
    ),
    other_files(
        "ifc_survey",
        ui_msg!("IFC Survey"),
        "{path} what an .ifc file holds, counted: never a product's name, an id or a value, so a file that must not leave the machine can \
         be described by running this and pasting the reply. `schema`, `encoding` (whether the text is UTF-8), `units`, `storeys` (each \
         one's `elevation`, its `placement_z` and the `lowest_product_z` of what it contains, in the file's length unit), `classes` (each \
         IFC class: `count`, `predefined` types, what its `bodies` are made of, `items` (bodies of 1, 2 or 3+ items), and how many are \
         `contained`, `aggregated`, `nested` and `typed`), `property_sets` and `quantity_sets` (name, `count`, the classes they are `on`, \
         the properties or quantities each carries with their types), `relations` by class, and `left_out`, the rows a cap held back (the \
         reply stays under 256 KiB)",
        ifc_survey,
        Files::Read,
    ),
    other("highrise", ui_msg!("Synthetic Highrise"), "{storeys?: 20} replace the project with an original 1–80 storey performance sample", highrise),
    other(
        "tower",
        ui_msg!("Reference Tower"),
        "{storeys?: 100, plate?: reference|small, annotation?: false, sheets?: false} replace the project with the original reference tower \
         of 1–100 storeys, about 10,000 elements and 195 rooms a storey: the baseline the core is measured on \
         (docs/spatial-core-plan.md); the `small` plate, 36 × 36 m, is the one compared with Revit (tools/revit-crosscheck). \
         With `annotation`, each storey's plan is detailed too: about 2,000 detail lines, text notes, filled regions and \
         dimensions on its walls; with `sheets`, a drawing set: each storey's floor plan, ceiling plan and two enlarged \
         halves on sheets of their own (A1-001 to A4-100), with general notes, and the project's 3D view, elevations, \
         section and schedules (A0-000, A5- to A7-)",
        tower,
    ),
    other_files(
        "autosave",
        ui_msg!("Autosave"),
        "{path, compress?} atomically write a recovery snapshot, keeping the project path and undo history: plain JSON, or zipped \
         with `compress: true`, as `save` writes",
        autosave,
        Files::Write,
    ),
    other_files(
        "recover",
        ui_msg!("Recover Autosave"),
        "{path, project?} open and validate a recovery snapshot; Save targets `project`, or asks for Save As without it",
        recover,
        Files::Read,
    ),
    edit_files(
        "insert",
        ui_msg!("Insert from File"),
        &[],
        "{path, ids?: [id, …], same_parameters?: [name, …]} elements of another project (.bimc, .bimcraft or .ifc) brought into this one: those `ids` names \
         (their ids there), else all of them, and what they point at that this project hasn't (a level they stand on is \
         this project's of the same name, where it has one). Each keeps its id unless this project has that id, and its GUID \
         unless this project has that GUID: then it's a copy, with a GUID of its own (the same file inserted into itself is \
         copied whole). What they point at among themselves follows them. A name or a number taken here gets ` 2`, ` 3`…; \
         types, families, materials and parameters this project hasn't come by name, and so do the line styles (with their line \
         patterns), fill patterns, filled region types and detail groups a detail line, a filled region or a group uses. Returns `ids` {there: here}, \
         `copies`, `library`, `left_out`",
        insert_from,
        Files::Read,
    ),
    edit_files(
        "link",
        ui_msg!("Link Model"),
        &["LK"],
        "{path, name?, at?: [x, y], angle?: degrees, by?: manual|base|shared, location?} another project (.bimc, .bimcraft or .ifc) \
         shown in this one as a reference that \
         can't be edited, as Revit's Link Revit: its walls, floors, roofs, columns, stairs and the rest of what it builds are \
         drawn in the plans, sections and 3D views, halftone, and snapped to; nothing of it is selected, scheduled, checked or \
         exported. It stands with its origin at `at` (default [0, 0]) turned `angle` about it; its levels stand at their own \
         elevations, on this project's levels at the same height. `path` is read now and again by `reload`, and kept as given: \
         a relative one is relative to this project's file. `name` defaults to the file's. `by: base` puts its Project Base Point \
         on this project's (turned `angle` about it, and raised to it); `by: shared` stands it where its shared coordinates say \
         (its active location, or `location`), by this project's active location: worked out each time it is drawn, never \
         written into its file. Returns `id`, `name`, `elements`, and where it stands: `at`, `angle`, `raised`",
        link_model,
        Files::Read,
    )
    .menu("Manage > Link Model"),
    other_files(
        "reload",
        ui_msg!("Reload Links"),
        "{id?} read the file of the link `id` again, for every link of that file, loading it if it was unloaded; or, without \
         `id`, the file of every link that is loaded: for a project that changed on disk. Returns `reloaded` (the links' names) \
         and `failed` ({name, error})",
        reload,
        Files::Read,
    ),
    edit_files(
        "reload_from",
        ui_msg!("Reload From"),
        &[],
        "{id, path} Reload From, as Manage Links has it: the file `path` (a .bimc, .bimcraft or .ifc) read in place of the one \
         link `id` reads, for every link of that file, each staying where it stands and loaded again if it was unloaded. A \
         relative `path` is relative to this project's file. A file that can't be read changes nothing. Returns `path`, \
         `links` (their names) and `elements`, how many the file holds",
        reload_from,
        Files::Read,
    ),
    edit(
        "unload",
        ui_msg!("Unload Link"),
        &[],
        "{id} unloads link `id`'s file, as Manage Links does: every link of that file stays where it stands and draws \
         nothing, and opening the project doesn't read it, until `reload` names one of them. Returns `unloaded` (the links' \
         names) and `path`",
        unload,
    ),
    other(
        "assets",
        ui_msg!("Asset Manager"),
        "{kind?: materials|fill_types|fill_patterns|line_patterns|line_styles|pictures} what the project draws with, as the \
         Asset Manager lists it: a list for each kind (`kind` answers its own alone), a row each with its `name`, library `id` \
         and `guid`, `uses` and `used_by`, where it is used: `{kind: element, id, category}` (a detail line its style, a face \
         painted its material, a filled region its type), `{kind: type, category, name, what}` (a wall type's layer, a pipe \
         type's material), or `{kind, name}` of a family, a material (its picture and fill patterns), a fill_type (its \
         patterns), a line_style (its pattern), a grid_type, a view_template, a group (a member of its type) or a \
         phase_override. A picture has its `size`, px, and `label`, the name it came in with. It changes nothing",
        assets,
    )
    .menu("Manage > Asset Manager"),
    edit(
        "delete_assets",
        ui_msg!("Delete Assets"),
        &[],
        "{materials?: [name, …], fill_types?, fill_patterns?, line_patterns?, line_styles?, pictures?} takes the named assets \
         out of the project, as the Asset Manager's Delete does: refused, saying what uses it, for one something else uses \
         (what is among those named, as a material's own picture, goes with it). Returns `deleted` ({kind, name})",
        delete_assets,
    ),
    other_files(
        "export_assets",
        ui_msg!("Export Assets"),
        "{path, materials?: [name, …], fill_types?, fill_patterns?, line_patterns?, line_styles?, pictures?} writes the \
         project's assets to a .bima file, to bring into another project with `import_assets`: those the lists name (a list \
         given as true takes every asset of its kind), or with none, every asset. What they need goes with them: a material's \
         fill patterns and picture, a fill type's patterns, a line style's line pattern. A .bima is a zip: `assets.json` (each \
         asset by name, with its GUID and its value as a project file writes it) and each picture as `images/<id>.png` or \
         `.jpg`, the file the project holds. Returns `path` and how many of each kind it holds",
        export_assets,
        Files::Write,
    ),
    edit_files(
        "import_assets",
        ui_msg!("Import Assets"),
        &[],
        "{path, materials?: [name, …], fill_types?, fill_patterns?, line_patterns?, line_styles?, pictures?, existing?: \
         skip|replace|rename} brings the assets of a .bima file (`export_assets`) into the project: those the lists name (true \
         for every asset of a kind), or with none, all of them, and what they need. An asset whose name the project has is \
         `existing`: skip (the default) keeps the project's, and what needs it uses it; replace puts the file's in its place; \
         rename brings it in as `name 2`, `name 3`…, and what came with it names it so. A picture the project holds (the \
         same pixels) is the project's. Each new asset keeps its GUID where the project has none of it. An asset this version \
         can't read is left out and said; a file of a newer format is refused. Returns `added`, `replaced`, `skipped`, \
         `renamed` ({kind, from, to}) and `left_out` ({kind, name, why})",
        import_assets,
        Files::Read,
    ),
    other_files(
        "links",
        ui_msg!("Manage Links"),
        "{kind?: projects|ifc|cad|pdf|images|clouds|models} every file the project reads from elsewhere, as Revit's Manage Links \
         lists them: a list for each kind (`kind` answers its own alone), one row for each file however many instances place \
         it. A row has `name`, `path` as the project keeps it (null for what was imported and keeps no path), `path_type` \
         (relative to this project's file, or absolute), `resolved` (where that is), `status` (loaded, not loaded, not found, or \
         imported: held in the project and not read again), `instances` (how many elements place it) and their `ids` (a link's, with each one's `names`); a CAD \
         drawing's and a scan's `source`, the file it came from. It changes nothing",
        links,
        Files::Read,
    )
    .menu("Manage > Manage Links"),
    other_files(
        "save",
        ui_msg!("Save"),
        "{path?, ifc_origin?, compress?} .bimc saves the project (Save As with a path); .bimt saves it as a template, which `open` starts \
         a new project from, and the project keeps its own file (the reply says `template: true`): compact JSON, \
         or with `compress: true` the same JSON in a zip of one entry, `project.json`, deflated on every core (several times \
         smaller, slower to save and open; a .json path is always plain; `open` reads either); .ifc exports IFC4, its \
         coordinates' origin at `ifc_origin`: internal (the default), base (the Project Base Point), survey (the Survey Point) or \
         shared (the map's coordinates themselves), with the active location's IfcMapConversion and IfcProjectedCRS, true north, \
         and the site's latitude and longitude where the project has a CRS; .glb exports the default 3D view's scene as \
         glTF 2.0 (metres, y up, a node for each element named by its id, GUID and category in `extras`; returns `elements` and \
         `triangles`); .svg or .png exports the lowest level's plan; .pdf prints every sheet, a page each",
        save,
        Files::Write,
    ),
    other_files(
        "export",
        ui_msg!("Export"),
        "{format, view?, views?, print_set?, path?, folder?, name?, folders?: flat|by_format, combine?, overwrite?: false, page?, quality?, \
         ifc_origin?, selected?, pdf?} \
         writes views, sheets, schedules or the project out as `format` (an id or an extension from `export_formats`: pdf, svg, \
         png, ifc4, glb, csv, xlsx…). `view` (or a list, `views`) is an element's id or GUID, a view's name or a sheet's number; \
         none or `project` is the whole project (model formats only); `print_set` names a set's views and sheets (`print_set`). `path` writes one file there (several views to a PDF go \
         in it as pages); or `folder` takes a file each, named by the `name` template (`{SheetNumber} - {SheetName}`, `{ViewName}`, \
         `{ProjectName}`, `{ViewType}`, `{Level}`, `{Scale}`, `{Format}`, `{Date}`, `{Time}`; `/` makes folders), numbered rather \
         than written over unless `overwrite`; `combine` names the one file each format that holds pages puts them all in. \
         `page`: {paper?: A3|ARCH D|Letter…, size?: [w,h] mm, orientation?: auto|landscape|portrait, margin?: mm, scale?: \
         original|fit|{custom: n}, anchor?: centre|top_left…, colour?: colour|grey|black, hairlines?, dpi?: 150, region?: [x1, y1, \
         x2, y2] (only what lies inside: a plan's model mm, a sheet's paper mm; every drawing format), pages?: [first, \
         last] or \"1, 3, 5-7\"}. `pdf`: {archive?: none|a1b|a2b|a2u|a3b|a4 (PDF/A, checked as it is written: a file that wouldn't be one \
         isn't written), version?: \"1.4\" to \"2.0\" (1.7), raster? (each page a picture at `page.dpi`), cut_marks? (the pages \
         of a tiled drawing get hairlines in the margin where they meet), title?, author?, subject?, keywords?: [..], creator?, producer? (omitted/null: defaults; blank: omit; otherwise as given)}. \
         `ifc_origin` is IFC's, as `save` takes it; `selected` (ids or GUIDs) the elements a BCF topic is about. Returns `written` ({path, format, of}) and `failed` ({of, format, \
         error})",
        export,
        Files::Write,
    ),
    other_files(
        "publish",
        ui_msg!("Publish"),
        "{name, folder?} writes publishing set `name` (`publish_set`) out: each of its folders' print sets as its format, \
         under the set's own folder (beside the project's file unless absolute) or under `folder` when given. Returns what \
         `export` returns: `written` (each file's path, format and what it is of), `failed` (what wasn't written and why; \
         the rest go on) and `cancelled`",
        publish,
        Files::Write,
    ),
    other(
        "export_formats",
        ui_msg!("Export Formats"),
        "{} the formats `export` writes: each one's `id`, `label`, `extension`, `family`, `status` (stable, experimental or \
         planned: listed, not written yet), what it `takes` (drawing, table, model), whether it `combines` sources in one \
         file and lays drawings on pages (`paged`); and the `tokens` a file name template may hold",
        export_formats,
    ),
    other(
        "undo",
        ui_msg!("Undo"),
        "{count?} takes back the last `count` steps (1 by default). In a Co-Work session, the caller's own last `count` edits, wherever \
         they are in the history; refused, saying who, when someone changed the same elements or the project's settings after them",
        undo,
    ),
    other(
        "redo",
        ui_msg!("Redo"),
        "{count?} does again the last `count` steps undone (1 by default). In a Co-Work session, the caller's own last `count` undos",
        redo,
    ),
    edit(
        "level",
        ui_msg!("Level"),
        &["LL"],
        "{elevation, name?, type?, extent?: [[x,y],[x,y]], elevation_base?: base|survey} a level at an elevation in mm (internal); \
         `extent`, the rectangle in plan its plane stretches over (south-west corner, then north-east), where sections, \
         elevations and the 3D view show it (without one, the model's, a metre past it); `elevation_base`, what its head shows \
         its elevation from: the Project Base Point (the default) or the Survey Point, the shared coordinates; `type`, the \
         level type its label draws in (`level_type`; the default without one). The reply gives `type` and `elevation_text`",
        level,
    )
    .menu("Architecture > Level"),
    edit(
        "grid",
        ui_msg!("Grid"),
        &["GR"],
        "{start: [x,y], end: [x,y], name?, type?} a grid line of the project's grid type `type` (its default type \
         without one); names follow the last grid: 1, 2… or A, B…",
        grid,
    )
    .menu("Architecture > Grid"),
    edit(
        "reference_plane",
        ui_msg!("Reference Plane"),
        &["RP"],
        "{start, end, up?: [x,y,z], name?, level?} a reference plane of the project: drawn along the line from `start` to `end` \
         ([x, y] on `level`, the lowest by default, or [x, y, z]), its other direction `up` (the vertical by default, so a line \
         drawn in plan makes an upright plane; tilt `up` for a sloped one). Work plane-based components are placed on it \
         (`component` `host`) and move with it; deleting it deletes them. A name is one plane's",
        work_plane::reference_plane,
    )
    .menu("Architecture > Reference Plane"),
    edit(
        "edit_work_plane",
        ui_msg!("Edit Work Plane"),
        &[],
        "{ids, host: {level: name|id} | {plane: name|id|GUID} | {face: {element: id|GUID, face}}} puts components on a level \
         (at their plan point, on it), a reference plane of the project or a face of a wall, a floor, a ceiling or a roof \
         (taken onto it; one from another plane or face keeps its Offset from Host). \
         {family, form | ref_line: id|GUID, host: {plane: name|id|GUID} | {line, face} | a name as the Work Plane dialog \
         lists it (`Reference Line 1 : Vertical`), keep?, dry_run?} puts a family's form \
         or reference line on another of its planes: it moves with the plane, as Revit's Edit Work Plane, keeping its profile \
         and start and end in the new plane's axes; with `keep` it stays where it is, which only a plane parallel to its old \
         one allows (a reference line, only one it already lies on)",
        work_plane::edit_work_plane,
    ),
    edit_files(
        "point_cloud",
        ui_msg!("Point Cloud"),
        &[],
        "{path | cloud, name?, level?, at?: [x, y], offset?, angle?, units?, spacing?, origin?, acquire?} brings in a laser scan (`path`: \
         PTS, XYZ, PLY, LAS or E57 (each of its scans placed by its pose), or a list of the files of one scan's stations, brought in as one; `units` of its coordinates mm, \
         cm, m (the default), in or ft; one point kept in each cube `spacing` mm wide) or places one the project holds again \
         (`cloud`, its name), as an element: its middle on `at` (the origin) and its foot on the level, or with `origin: file` \
         where its file's coordinates put it, or with `origin: shared` where they put it as the map's, by the active location \
         (`acquire: true` first sets the location from the scan, so its middle lands at the origin and its foot on 0); `offset` raises its middle over the level, `angle` turns it. Returns its id, the \
         scan's name, the points kept and read, and where its middle was in the file",
        point_cloud,
        Files::Read,
    ),
    edit_files(
        "import_mesh",
        ui_msg!("Import Mesh"),
        &[],
        "{path, level?, at?: [x, y], units?, up?} brings in the 3D objects of an OBJ (with the MTL library it names) or a glTF \
         2.0 (`.gltf` with its buffers, or `.glb`): each object of the file (an OBJ's `o` or `g`, a glTF's node with a mesh) a \
         Generic Model family of its name, made of its triangles grouped by material, and placed where the file has it, on \
         `level` (the lowest by default) with the file's origin on `at` (the project's origin unless given). `units` of an \
         OBJ: mm, cm, m (the default), in or ft; `up`, the axis its file stands on: y (the default, as most programs write \
         OBJ) or z. A glTF is in metres with y up, as its specification says. The file's materials come in with their \
         colours and opacity, where the project has none of their name. Returns `components` and `families` made and what was \
         `left_out` (lines and points, textures, a compressed mesh, an object past what a family may hold)",
        import_mesh,
        Files::Read,
    ),
    edit_files(
        "reload_mesh",
        ui_msg!("Reload 3D Model"),
        &[],
        "{path, from?} reads the 3D model `path` again (an OBJ or glTF brought in by `import_mesh`, its path as `links` lists it \
         under `models`), or with `from` another file in its place (Reload From): each family made from it has its forms \
         rebuilt from the object of its name, about the point it stood on, so its components stay where they are and show what \
         the file holds now. Returns `path`, `reloaded` (the families) and `missing` (those whose object the file no longer has, \
         left as they were)",
        reload_mesh,
        Files::Read,
    ),
    edit_files(
        "import_cad",
        ui_msg!("Import CAD"),
        &[],
        "{path | cad, name?, level?, view?, at?: [x, y], position?, acquire?, units?, scale?, angle?, layers?, colors?, link?} brings in a \
         DXF drawing (`path`: an ASCII DXF of any version, or a DWG, which the desktop and the command line read as DXF) or places one the project holds again (`cad`, \
         its name), as an element in every plan of `level`, or with `view` (a plan) in that view only. `units` of the drawing: \
         auto (the default: what its file says, else mm), mm, cm, m, in or ft; or `scale`, mm to each of its units. `position`: \
         center (the default: the middle of the drawing on `at`, the origin unless given), origin (its origin on `at`) or \
         shared (where its coordinates, the map's, put it by the active location, turned and scaled to match; `acquire: true` \
         first sets the location from the drawing, so its middle lands at the origin); \
         `angle` turns it about `at`, degrees. `layers`: visible (the default: those its file has on and thawed), all, or a list \
         of those to show. `colors`: preserve (the default), invert or black. `link: true` remembers the file, so `reload_cad` \
         and opening the project read it again. Returns its id, the drawing's name, its unit, entities and layers, its extents \
         in the model, how many entities lie far from the rest (they're left out of its extents) and what was left out, with `notes` on what a DWG's read left out, \
         and `elevations`: how many of its lines, polylines and points have an elevation (z) and their range, mm, by layer \
         (`{\"count\": 0}` when none has). Most programs write a flat drawing's lines at 0, so a range that isn't all 0 is \
         what tells a contour map",
        import_cad,
        Files::Read,
    ),
    edit_files(
        "import_capture",
        ui_msg!("Import Kinect Capture"),
        &[],
        "{path, name?, level?, at?: [x, y], offset?, angle?, terrain?, cloud?, mesh?, spacing?, max_terrain_points?, seat?} \
         brings in a Kinect / HomeMaker site-capture bundle (`capture.json` schema 1): `plan.dxf` as a snappable CAD \
         underlay, `ELEV` layer elevations as a Toposolid terrain (unless `terrain: false`), `cloud.ply` (converted from \
         Y-up metres to Z-up mm) as a PointCloud, and `mesh.glb` as a Generic Model mesh. `seat: true` seats local ground \
         to the level elevation",
        capture::import_capture,
        Files::Read,
    ),
    edit_files(
        "import_odm",
        ui_msg!("Import ODM Scan"),
        &[],
        "{path, name?, level?, at?: [x, y], offset?, angle?, scale?, units?, up?, slice_height?, floor_height?, \
         ground_band?, terrain_step?, ground_percentile?, ground_zero?, terrain?, cloud?, mesh?, max_cloud_points?, \
         max_terrain_points?, seat?, save?} brings in an OpenDroneMap / WebODM photogrammetry model (directory, `.obj`, or \
         `.zip` archive): drops unreferenced vertices, normalizes ground elevation at `ground_percentile` (default 1%), \
         slices horizontal `WALL`/`FLOOR` plan lines into a snappable CAD underlay, samples ground-band `Toposolid` \
         terrain, imports the 3D surface mesh, and samples texture-colored RGB points into a PointCloud. Optional `save` \
         writes a HomeMaker-compatible capture bundle directory",
        capture::import_odm,
        Files::Conditional,
    ),
    other(
        "captures",
        ui_msg!("List Captures"),
        "{} lists imported Kinect / ODM reality capture groups (plan CAD, point cloud, mesh, terrain, and deviation \
         heatmap IDs), their XY bounds, and the authored building footprint",
        capture::captures,
    ),
    edit(
        "align_capture",
        ui_msg!("Align Capture"),
        &[],
        "{capture?, dx?, dy?, dz?, angle?, about?: [x, y], place_at?: [x, y], seat?, percentile?, keep_terrain?, level?} \
         moves and/or rotates all elements of an imported reality capture together (CAD plan, point cloud, mesh, and \
         terrain) without moving the authored building. `place_at` shifts the capture so that scan point lands under the \
         building footprint center (Move House); `seat: true` auto-seats ground vertically",
        capture::align_capture,
    ),
    edit(
        "seat_capture",
        ui_msg!("Seat Capture"),
        &[],
        "{capture?, level?, percentile?, margin?, cell?, keep_terrain?} samples imported capture ground elevation beneath \
         the authored building footprint and shifts the capture vertically so local ground sits at the level elevation \
         without moving the building",
        capture::seat_capture,
    ),
    edit_files(
        "capture_deviation",
        ui_msg!("Capture Deviation"),
        &[],
        "{capture?, cloud_id?, path?, tolerance?, max_distance?, max_samples?, heatmap?, include_toposolid?, level?, save?} \
         computes as-built deviation distances from a capture, point cloud, or external scan file against the authored BIM \
         model (mean, p50, p95, max, % within tolerance, histogram, and top 20 worst elements). With `heatmap: true` \
         (default), inserts a color-coded 3D RGB deviation heatmap PointCloud; optional `save` directory writes \
         `deviation.json` and `deviation-heatmap.ply`",
        capture::capture_deviation,
        Files::Conditional,
    ),
    edit_files(
        "image",
        ui_msg!("Image"),
        &[],
        "{path | picture, level?, view?, at?: [x, y], width?, link?, page?, front?, snaps?} places a picture in the plans of `level` (the \
         first unless given), or with `view` (a plan) in that view only, as Revit's Insert > Image and Insert > PDF. A PDF's \
         `page` (the first unless given) is drawn over white at up to 150 dpi and 4096 px a side, and placed at its paper's \
         size at the plan's scale unless `width` says, so a drawing made at that scale lies true. A PNG or JPEG file (`path`, taken into \
         the project as it is, a JPEG staying a JPEG, halved to fit 4096 px a side; one picture for the same file) or a picture the project holds (`picture`, its \
         id from `assets`). Its middle stands on `at` (the origin unless given), `width` mm across (10 mm a pixel unless \
         given), as tall as its pixels say; it is drawn under the model, as a CAD import is, and moves and copies as any \
         element. `link: true` keeps its file, which `reload_image` and Manage Links read again. `front: true` draws it over \
         the model. `snaps: true` (a PDF's, `modify` sets it after) snaps to its lines and its shapes' edges, their ends and \
         middles, as a CAD import's; its letters aren't snapped to. A PDF's text is drawn in the \
         fonts it embeds; one it only names, if of a standard family (Arial or Helvetica, Times New Roman, Courier New), in \
         this computer's font of it or one of the same widths (Liberation), else in a stand-in. Returns `id`, `picture`, `size` (px), `width` and `height` \
         (mm), and `missing_fonts`, the fonts drawn in a stand-in, when there are any",
        image,
        Files::Read,
    ),
    other_files(
        "pdf_pages",
        ui_msg!("PDF Pages"),
        "{path} the pages of a PDF, which `image` places one of: `pages` [{page, size: [w, h]}], each page's size on paper, mm. It \
         changes nothing",
        pdf_pages,
        Files::Read,
    ),
    edit_files(
        "reload_image",
        ui_msg!("Reload Image"),
        &[],
        "{id, path?, page?} reads linked image `id`'s file again (a PDF's page again, or `page`), for every image placed from it; with `path`, Reload From: that file \
         in its place (an image brought in unlinked too), linked to it from then on. Each keeps its middle and its width. \
         Returns `picture` and `images`, the ids of those that read it",
        reload_image,
        Files::Read,
    ),
    edit(
        "cad_layers",
        ui_msg!("CAD Layers"),
        &[],
        "{id, hide?: [layer, …], show?: [layer, …], view?} a CAD import's layers, each with its colour and linetype and whether \
         it's shown; `hide` and `show` change which it shows in every view, or with `view` in that view only (its \
         Visibility/Graphics, by the drawing's name)",
        cad_layers,
    ),
    edit_files(
        "reload_cad",
        ui_msg!("Reload CAD"),
        &[],
        "{cad, path?} reads a linked CAD drawing's file again, so every import of it shows what the file holds now (opening the \
         project does too); with `path`, Reload From: reads that file in its place (an imported drawing too), linked to it from \
         then on. Returns whether it changed",
        reload_cad,
        Files::Read,
    ),
    other(
        "cad_query",
        ui_msg!("Query"),
        "{id, at: [x, y], reach?} what of a CAD import lies nearest `at`, within `reach` mm (100 unless given): its kind, layer, \
         colour, linetype and weight, as Revit's Query, and its `z`, mm, when it has an elevation: one number, or one for \
         each of its points (a 3D polyline)",
        cad_query,
    ),
    edit(
        "wall",
        msg!("Wall"),
        &["WA"],
        "{points: [[x,y],…], closed?, type?, level?, top_level?, top_offset?, height?, base_offset?, arc?, slant?, location?, attach_top?, \
         attach_base?, room_bounding?} one wall per segment of its location line; up to the next level, or `height` mm tall (unconnected), or up \
         to `top_level`, `top_offset` mm above it (0; negative, below it; the top must stay above the base). `arc`: degrees each turns from its start to its end, counter-clockwise (180, a half circle bulging to \
         its right). `slant`: degrees its faces lean from upright about its location line at its base (Revit's Cross-Section \
         Slanted), toward its exterior positive, up to 60 either way; a curtain wall's grid leans with it. `location`: the line \
         of it the points are on: centre (the default), core-centre, exterior-finish, \
         interior-finish, exterior-core or interior-core; its exterior side is to the left of its start to its end, so walls \
         drawn clockwise face out. `attach_top`, `attach_base`: a roof or floor its top follows from below, or its base stands \
         on. `room_bounding`: false for a wall rooms run past (a low wall, a balustrade); true, the default, bounds them",
        wall,
    )
    .menu("Architecture > Wall"),
    edit(
        "door",
        ui_msg!("Door"),
        &["DR"],
        "{at: [x,y] | wall: id, offset?, type?, family?, level?, mark?, flip_facing?, flip_hand?, slanted?} in the wall under `at`, \
         or in `wall` centred `offset` mm from its start; without `level`, prefer the lowest level at or above elevation 0 \
         whose plan cuts a wall there, then the highest below 0; with `family`, a door family's `type` (its first by default), \
         which sizes the opening and draws the door; an explicit `level` different from the wall's places it at that \
         level's elevation, otherwise at the wall's base; it may rise past a low wall's top, as Revit lets it. In a slanted \
         wall it stands upright (Revit's Vertical) unless `slanted`, when it leans with the wall; the wall is cut the same",
        door,
    )
    .menu("Architecture > Door"),
    edit(
        "window",
        ui_msg!("Window"),
        &["WN"],
        "{at: [x,y] | wall: id, offset?, sill?, type?, family?, level?, mark?, flip_facing?, slanted?} like door; `sill` defaults to the \
         type's (a family's `Sill Height`) and must be under the wall's top, while its head may rise past the top, as Revit \
         lets it (the wall is notched up to its top)",
        window,
    )
    .menu("Architecture > Window"),
    edit(
        "floor",
        ui_msg!("Floor"),
        &[],
        "{boundary?: [[x,y],…], openings?: [[[x,y],…],…] | sketch?: [[[x,y],[x,y]],…], level?, type?, offset?, slope?, arrow?: \
         [[x,y],[x,y]], structural?, outline?: \"centre\" | \"exterior-finish\" | \"interior-finish\" | \"exterior-core\" | \
         \"interior-core\", outline_offset?} a slab (a structural one with `structural`, as Revit's Floor: Structural), its top at \
         the level, or `offset` mm above it, open through `openings` (holes inside it, apart); no boundary = the outline of the \
         level's walls along their centre lines, or along `outline`'s face, `outline_offset` mm out from it (a positive offset \
         moves the line away from the wall, so `interior-core` is the floor inside the finish faces and `interior-finish` is \
         smaller still), open over each loop of them standing free inside, joined to none of the outer ones and with no room \
         in it (a courtyard); a core outline needs every wall of the level to have a structural layer, and says which wall has \
         none. Give `boundary` or `outline`, not both. Sloped: its top rises `slope` degrees (negative, falls) along \
         the slope arrow, from its tail, where it's at the offset, toward its head. Its top's model pattern starts at \
         `pattern_origin` and turns by `pattern_angle` (see modify). An outline, and each opening, is simple: \
         no edge across another or along it, none ending part way along one, no spike or keyhole slit (`ceiling`, `roof` \
         and `shaft` too, and `modify`, `move` and `edit_boundary` of any of them: they are refused, saying which edges); a \
         file that has one still opens, and works until a command changes its outline",
        floor,
    )
    .menu("Architecture > Floor"),
    edit(
        "ceiling",
        ui_msg!("Ceiling"),
        &[],
        "{point: [x,y] | boundary: [[x,y],…], openings?: [[[x,y],…],…] | sketch: [[[x,y],[x,y]],…], level?, type?, offset?} a ceiling, its underside \
         `offset` mm (2600) above the level, open through `openings` (holes inside it, apart): in the room around `point`, out \
         to its walls' faces and round the walls standing inside it, or along `boundary`. Reflected ceiling plans show it",
        ceiling,
    )
    .menu("Architecture > Ceiling"),
    other(
        "sketch",
        ui_msg!("Sketch"),
        "{lines: [[[x,y],[x,y]],…] | wall: id|guid, face: \"centre\" | \"exterior-finish\" | \"interior-finish\" | \
         \"exterior-core\" | \"interior-core\", offset?: mm} solves a sketch without making anything, as Finish Edit Mode \
         does: lines in any order, either way round, joined end to end (within 1 mm) into closed loops; a loop inside no \
         other (or inside a hole) an outline, counter-clockwise, one inside an outline a hole in it, clockwise. Gives each \
         region's `outline`, `holes` and `area_m2`, or every problem with the lines it's about (numbered from 0): ends no \
         other line meets, lines that intersect or overlap (a line too: a polyline round a bow tie crosses itself), three \
         or more lines at a point. With `wall`, gives that wall's line on `face`, `offset` mm from it, instead: the line \
         Pick Walls would place; a core face of a wall with no core falls back to its finish face. A sketch is solved as \
         the straight pieces its lines are drawn with (an arc, a circle or a curve is cut into chords, a circle into up to \
         8,193): past 200,000 of them, or when they lie so close together that telling which cross takes more than six \
         million steps, it is refused at once. `sketch` on floor, ceiling, roof and shaft, and edit_boundary, take the same \
         lines for one outline and its holes",
        sketch_lines,
    ),
    edit(
        "shaft",
        ui_msg!("Shaft Opening"),
        &[],
        "{boundary: [[x,y],…], openings?: [[[x,y],…],…] | sketch: [[[x,y],[x,y]],…], level?, top_level?, height?, base_offset?} a hole through the \
         floors, ceilings and roofs it passes through, from `base_offset` above the level up to the next level, or `height` \
         mm, or up to `top_level`, open there through `openings` (holes inside it, apart)",
        shaft,
    )
    .menu("Architecture > Shaft"),
    edit(
        "edit_boundary",
        ui_msg!("Edit Boundary"),
        &[],
        "{id, sketch?: [[[x,y],[x,y]],…]} redraws a floor's, a ceiling's, a roof's footprint's or a shaft's outline and its \
         holes (a floor's or a ceiling's openings, a roof's courtyards; a shaft has none) as a sketch, all at once (see \
         `sketch`); a roof's gable edges stay gables where the new footprint has the same edge. Roof lines may carry \
         `slope` (degrees, 0 inherits) and `defines_slope` (false upright, true sloping); explicit choices override the \
         old gable choice. Without `sketch`, gives these choices with the \
         outline and holes it has now, as the lines to edit. The line a Pick Walls placed in the window's sketch remembers its \
         wall and face while that sketch is open, never in the project: a command gives every line by its coordinates, and \
         `floor`'s `outline` takes their place. The outline must be simple, as `floor` says; a line that \
         crosses itself is found as two that cross are. A framing system's contour is one simple polygon with holes in it, and \
         drawing it again lays its `auto/` members again inside it, as its plan grips do",
        edit_boundary,
    ),
    edit(
        "room_finish",
        ui_msg!("Room Finish"),
        &[],
        "{id, part?: floor|ceiling, action: disconnect|regenerate} a room's own floor or ceiling, the one its type makes for it \
         (`type {category: room, floor, ceiling}`) and keeps along its boundary at the walls' faces. `id` is the room (then \
         `part` says which) or the floor or the ceiling itself. `disconnect` lets it go: it stays as it is, an ordinary floor \
         or ceiling that can be edited freely, and nothing connects it again. `regenerate` makes a new one for a room whose \
         own was disconnected or deleted. While connected, its outline, level, type and offset are the room's: `edit_boundary` \
         and `modify` of those are refused, and moved, it is put back. `elements` gives a room's `floor` and `ceiling` \
         ({connected: guid}, or disconnected) and a connected floor's or ceiling's `room`",
        room_finish,
    ),
    edit(
        "edit_shape",
        ui_msg!("Modify Sub Elements"),
        &[],
        "{id, points?: [{at: [x,y], z, id?}, …], lines?: [{a: [x,y], b: [x,y], id?}, …], absolute?} gives a floor's top, or a \
         flat roof's by footprint (its underside following), its shape anew, all at once: points `z` mm above (negative, below) where its top would be without them (with `absolute`, \
         at that elevation), and split lines it folds along, between which it's flat triangles, merged where neighbours lie \
         in one plane: falls to drains, ridges, valleys. Its outline's and openings' corners stay at 0 unless a point is \
         there; a line's end that is no point and no corner becomes a point at the height the top has there. Sent back with \
         its `id`, a point or a line keeps it. A shaped floor has no slope arrow, a shaped roof no `slope`. Without `points` or `lines`, gives the \
         shape: its points and lines with their ids, its corners at their heights, how many planes (`faces`) and its top's \
         lowest and highest (`top`, mm above zero)",
        edit_shape,
    ),
    edit(
        "add_point",
        ui_msg!("Add Point"),
        &[],
        "{id, at: [x,y], z?, absolute?, offset?} a point on a floor's or flat roof's top: `offset` mm over the top as it is \
         there now (Revit's Along Surface), or `z` mm above where it would be without its shape (with `absolute`, at that \
         elevation); with neither, at the height the top has there now. Within a millimetre of a point it has, sets that \
         one's height",
        add_point,
    ),
    edit(
        "add_split_line",
        ui_msg!("Add Split Line"),
        &[],
        "{id, a: [x,y], b: [x,y]} a line a floor's or flat roof's top folds along; an end that is no point of its shape and no corner of its \
         outline or an opening becomes a point, at the height the top has there now",
        add_split_line,
    ),
    edit(
        "reset_shape",
        ui_msg!("Reset Shape"),
        &[],
        "{id} takes a floor's or roof's points and split lines all off: it's flat at its offset again",
        reset_shape,
    ),
    edit(
        "falls",
        ui_msg!("Falls"),
        &[],
        "{id, drains: [[x,y], …], fall: 1.5, ridges?: [[[x,y], [x,y]], …]} gives a floor's or flat roof's top falls to its \
         drains, at no less than `fall` %: `ridges` (each from the outline, an opening or another ridge to another) split it \
         into parts, each needing a drain; in a part each drain takes what is nearest it, a ridge runs at the top's height \
         where two meet, a valley runs from each drain to each corner of its part (round an opening's corners, which lie on \
         the drain's cone, where it can't see straight), and each drain goes down as far as `fall` takes its farthest corner. \
         Its shape is given anew (points and split lines, as `edit_shape` would); the reply gives each drain's depth, how many \
         planes (`faces`) and its top's lowest and highest. Refused, saying why and where: a corner a drain can reach only \
         over the outline or a ridge, or a plane that can't fall as asked to a drain",
        falls,
    ),
    edit(
        "mass",
        ui_msg!("Mass"),
        &["MS"],
        "{boundary: [[x,y],…], level?, top_level?, height?, base_offset?, top?: [[x,y],…], lean?: [dx,dy], name?} a mass, Revit's \
         conceptual volume: the footprint extruded from `base_offset` above the level up to the next level, or `height` mm, or up \
         to `top_level`. With `top`, an outline of as many points as the footprint (twin for twin, running the same way round), \
         it is lofted straight from the footprint to it; `lean` makes one by moving the footprint sideways by [dx, dy] for its \
         top, a sloped mass. Drawn dashed in plans and sections (the outline at the height they cut it, between the two when \
         lofted), a see-through solid in 3D; its own category, `mass`, which views may hide. Its areas and volumes, per level \
         too, are those of the cross sections between its outlines, exactly. Make \
         floors from it with `mass_floors`, walls, a floor and a roof from its faces with `wall_by_face`, `floor_by_face` \
         and `roof_by_face`",
        mass,
    ),
    edit(
        "mass_floors",
        ui_msg!("Mass Floors"),
        &["MF"],
        "{mass?, type?, prune?} a floor of the footprint at each level the mass crosses, from the one at its base up to, not \
         including, the one at its top; every mass when no `mass`. The floors it makes hold their mass and level (`Mass Floor`), \
         so a second run makes no second floor: it gives the ones there the mass's footprint now (and the `type` if given), \
         and lists in `stale` those on a level the mass no longer crosses, which `prune` deletes. The reply has `ids` (every \
         floor of the mass), `made`, `updated`, `stale` and `removed`. `schedule {category: massfloors}` lists each mass's \
         floor area and volume on each level",
        mass_floors,
    ),
    edit(
        "wall_by_face",
        ui_msg!("Wall by Face"),
        &["WB"],
        "{mass, faces?: [edge, …], type?, location?} a wall on each edge of the mass's footprint (numbered from its first \
         point), or the `faces` given, as tall as the mass; its exterior finish on the edge, facing out (`location` changes \
         that line). Ordinary walls from then on",
        wall_by_face,
    ),
    edit(
        "curtain_part",
        ui_msg!("Curtain Part"),
        &[],
        "{wall, part: panel|vertical|horizontal|corner|edge, column, row | parts: [{part, column, row}, …], type: name|null | reset: true} \
         gives one part of a curtain wall, or several in one step, another type, or with null none at all, or with `reset` what its \
         pattern says. A `corner` is the corner mullion at the wall's start (column 0) or end (1), row 0, on the wall that holds it; \
         with none, the walls take their borders there. An `edge` is the border mullion along an edge of a wall with a profile or an \
         attached top or base: column its ring (0 the outline, then each hole), row the edge from the ring's first point. \
         `curtain_parts` lists where they are. Returns the edit's `id`",
        curtain_part,
    ),
    edit(
        "curtain_grid",
        ui_msg!("Curtain Grid"),
        &["CG"],
        "{wall, way: vertical|horizontal, at | line, at | line, reset: true} adds a grid line to one curtain wall, `at` mm along it \
         from its start or up from its base; with the mullion of the pattern's A1. Or moves `line`, a grid's column or row as \
         `curtain_parts` lists it, to `at`. A grid added or moved is `manual`, and stays when the pattern changes, which moves all the \
         `auto` ones. `reset` takes a manual grid off: one moved goes back to its pattern's place. Returns its `line`, `id` and `guid`",
        curtain_grid,
    ),
    edit(
        "curtain_segment",
        ui_msg!("Add/Remove Segments"),
        &["AS"],
        "{wall, parts: [{part: vertical|horizontal, column, row}, …] | part, column, row, restore?: true} takes segments of a curtain \
         wall's grid lines off, as Revit's Add/Remove Segments: a segment is the stretch of a line beside one cell, named as `curtain_parts` \
         names the mullion on it. The cells either side make one panel, of the first cell's type, and its mullion goes. A merge must be a \
         rectangle, and what's left inside one goes too; a border can't go, nor a line beside a wall standing in a cell. `restore` puts \
         back the whole line through the merged panel, leaving two. Returns the wall's `removed`",
        curtain_segment,
    ),
    other(
        "curtain_parts",
        ui_msg!("Curtain Parts"),
        "{wall} a curtain wall's parts (part, column, row, type, size, centre, turn), its `grids` (way, line, at, kind: auto|manual), \
         its `edits`, the `walls` in its cells and the segments `removed` from its grid lines",
        curtain_parts,
    ),
    edit(
        "curtain_panel_wall",
        ui_msg!("Replace Panel with Wall"),
        &["PW"],
        "{wall, column, row, type?} a real wall of a plain type in place of a panel, which hosts doors and windows. It stays \
         fitted to its cell (a merged panel's whole, named by any of its cells), joins nothing and bounds no room; delete it to have the panel back. If its cell goes from the \
         wall it goes too, with a `warning`, and the command is refused if it holds anything. Returns its `id`",
        curtain_panel_wall,
    ),
    edit(
        "floor_by_face",
        ui_msg!("Floor by Face"),
        &["FB"],
        "{mass, type?} a floor on the mass's top face: its top at the mass's top level, or `height` over its base. An ordinary \
         floor from then on",
        floor_by_face,
    ),
    edit(
        "roof_by_face",
        ui_msg!("Roof by Face"),
        &["RB"],
        "{mass, type?, slope?, overhang?} a roof on the mass's top face, flat unless it has a `slope` (degrees), over the mass's \
         top level or `height` over its base. An ordinary roof from then on",
        roof_by_face,
    ),
    edit(
        "update_by_face",
        ui_msg!("Update to Face"),
        &["UF"],
        "{mass?, ids?} rebuilds what `wall_by_face`, `floor_by_face` and `roof_by_face` made from the mass as it is now (Revit's \
         Update to Face): the walls on its edges, as tall as it is, a floor and a roof on its top face. The ones of `mass`, or the \
         `ids` given, or every one in the project; what was done to them since (their type, a roof's slope) stays. A face that \
         is gone (a footprint with fewer corners) refuses the lot and says which; a deleted mass's are ordinary elements. Revit \
         has no default shortcut for it: UF is BIMCraft's. The reply has `updated` and `unchanged`",
        update_by_face,
    ),
    edit(
        "show_mass",
        ui_msg!("Show Mass"),
        &["MH"],
        "{view?, show?} hides the masses in a view if it shows them, shows them if it hides them (or as `show`, a yes or no, \
         says): the `mass` category of `graphics {hide|show}`, in one step. The reply has `shown` and `hidden`, the categories \
         the view hides. Revit's Show Mass has no default shortcut; MH is BIMCraft's",
        show_mass,
    ),
    edit(
        "room",
        ui_msg!("Room"),
        &["RM"],
        "{point: [x,y], level?, type?, name?, number?, top_level?, limit_offset?, base_offset?, frozen?} bounded by the walls and the \
         room separation lines around the point (walls the level's `computation_height` cuts; separation lines whatever their \
         height). Placed where nothing encloses it, or in a space another room has (two rooms can't share one; the first \
         keeps it), it is placed unbounded, a 1000 mm square, and the reply has a `warning`. Its height is Revit's: from \
         `base_offset` mm over its level (0) up to `limit_offset` mm over its upper limit `top_level` (null: Not Bounded, \
         over its own level). Unless given, 300 mm under the level above (`top_level` that level, `limit_offset` -300), or \
         with none above, not bounded and 2500 mm tall. `elements` gives its `unbounded_height` and `volume_m3`, its area \
         times that height. \
         `frozen` (a yes or no; also `modify {id, frozen}`) keeps the boundary the room has now: it keeps its size whatever \
         the walls do, and the walls are never searched for it again, which saves time in a project of many rooms. Unfrozen, \
         it follows the walls again. Only an enclosed room can be frozen",
        room,
    )
    .menu("Architecture > Room"),
    edit(
        "property_line",
        ui_msg!("Property Line"),
        &[],
        "{points: [[x,y],…] | sketch: lines as a floor's, name?, level?} a named closed property boundary (mm), on the lowest \
         level unless given; a sketch is solved into one ring, as Massing > Property Line draws it. \
         A repeated closing point is accepted. The outline must be simple, without crossings, spikes or repeated corners. \
         Plans draw a dash-dot boundary with its name and area. `elements` gives area_m2, perimeter_m and segments \
         (length in mm, bearing in survey quadrants, azimuth clockwise from north: the map's, turned by the georeference's \
         `rotation`; without one, the project's +y). Schedules list name, area and perimeter. \
         IFC writes closed curves in the site's FootPrint. Returns id, name, area_m2",
        property_line,
    ),
    edit(
        "toposolid",
        ui_msg!("Toposolid"),
        // No `TS` until the Massing tab's Toposolid tool lands: a shortcut the keyboard lists has to do something.
        &[],
        "{type?, boundary?: [[x,y],…], sketch?: […], points?: [[x,y,z],…], level?, offset?, interval?, name?} a solid \
         topographic element (Revit's Toposolid): its boundary in plan, as `sketch` (the Editor's lines, solved into one \
         ring as a floor's are) or `boundary`, its `type` (the layers it is made of, and so how thick it is), \
         its top `offset` mm over its level (0). `points` are survey points, their z in project coordinates, stored above \
         the flat top; the top is shaped by them and by split lines as a floor's, so `add_point`, `edit_shape`, \
         `add_split_line` and `reset_shape` take it. `interval` is the mm between the contour lines plans draw (1000; 0 \
         for none). Its type's top material's surface pattern lies over the whole top from `pattern_origin` and turned by \
         `pattern_angle`, as a floor's (`modify` sets both). Returns id, name, area_m2, volume_m3, thickness, top and bottom",
        toposolid,
    ),
    other(
        "contours",
        ui_msg!("Contours"),
        "{id} a toposolid's contour lines: at each multiple of its `interval` between its top's lowest and highest, the \
         segments where its top crosses that height (mm, in the project's z). Returns `levels`, each with its `z` and its \
         `lines` [[x,y],[x,y]]",
        contours,
    ),
    edit(
        "room_separator",
        ui_msg!("Room Separator"),
        &[],
        "{points: [[x,y],…], level?, closed?} room separation lines along `points`, one per segment (`closed` joins the last \
         to the first): they bound rooms as walls do, to split an open space (a living room and its corridor) into rooms, \
         and are nothing else, with no solid, no cut and no area. Returns their ids",
        room_separator,
    ),
    edit(
        "rebar",
        ui_msg!("Rebar"),
        &[],
        "{points: [[x,y,z],…], diameter, host?, grade?, layer?, closed?, count?, step?, level?} a reinforcing bar bent along `points` \
         (mm; z over the level), `diameter` mm thick (3 to 100), of steel `grade` (CA-50 unless told). `host` is the beam, \
         column, footing or floor it reinforces (the level is then its level) and it goes with; `closed` joins the last point \
         to the first, a hoop. With `count` bars (up to 1000), each is `step` [dx,dy,dz] from the last: a layer of bars, or \
         hoops along a beam. Returns their ids. Its schedule lists \
         Grade, Diameter, Length and Weight (kg, of steel at 7850 kg/m³), and a grouped one is a bar schedule",
        rebar_bars,
    ),
    edit(
        "reinforce",
        ui_msg!("Reinforce"),
        &[],
        "{host | hosts: [id, …], preset?, cover?, grade?, grade_stirrup?, clearance?, …} bars by rules for a beam, a column, a footing or a floor: the engineer \
         says how many, how thick and how far apart (no standard's number sets them) and it lays them inside the cover and checks \
         that they fit, saying what to change. All: `cover` (mm: one number, or {top, bottom, sides}, top and bottom the faces of a \
         beam, a footing or a floor and the ends of a column; else the host's Cobrimento or ConcreteCover parameter), `grade` \
         (CA-50), `grade_stirrup` (the stirrups' and ties'), `clearance` (least mm between bars; their thickness, at least 20, \
         unless told). A spacing is the most between bars: they are spread evenly, so the last is where the first is from the \
         other end. Beam: `bottom` and `top` {count, diameter, hook?} (`hook`, the straight leg in mm turned up from the bottom bars and down from the top ones at both ends, or {start, end}); `bottom.bent` {count, angle?, top?} bends `count` of the inner bottom bars up at each end (layer `bent`): they run `top` mm along the top face from each end (a fifth of the length unless told), slope down `angle` degrees (15 to 75, 45 unless told) and run along the bottom, and have no hook; `stirrup` {diameter, spacing, ends?: {length, spacing}, hook?} \
         (`ends` closer in the first and last `length` mm; `hook` a tail in mm at the ends); `skin` {diameter, spacing} up each \
         side between the rows; `anchor` {start?, end?} mm the bars run past the ends (0 flush, none a cover short). Column: \
         `bars` {diameter, x?, y?, hook?, jog?} (`hook`, a leg turned into the section at the foot and the top, or {below, above}; `jog` {by, from_top, slope?} steps the bars in `by` mm toward the axis, starting `from_top` mm below the top and running `slope` mm up for each mm across (6 unless told), to leave room for the column above; bars along each face across its width and across its depth, corners counted, \
         2 each; a round column takes `count` instead of x and y, evenly round its circle, with hoops of 24 sides), `stirrup`, `ties` {diameter, hook?} \
         across a rectangular section between bars that are not at a corner (`hook`, a tail in mm at each end), `anchor` {below?, above?}. \
         Footing: `mesh` {x?, y?: {diameter, spacing}, hook?} (hook turns the ends up; a round footing's bars stop at its circle). Floor: `bottom` and \
         `top` {x?, y?: {diameter, spacing}, hook?} (bars along east and north; `hook`, a leg turned up from a bottom mesh and down from a top one), \
         stopping a cover short of its outline and its openings; a sloped floor's bars follow its top, the cover square to it. \
         The bars are `rebar` elements of the host, each on a `layer`; reinforcing again replaces the ones it made and leaves \
         any drawn by hand. `check` \"NBR 6118\" (with `aggressiveness` 1 to 4 for the cover, and `fck` in MPa) or \"EN 1992-1-1\" (with `exposure`, one of X0, XC1 to XC4, XD1 to XD3, XS1 to XS3, for the cover; `fck` and `fyk` in MPa, which its least steel and stirrup ratio need) adds `notes` to the reply where the bars made fall short of that standard's usual limits (cover, bar sizes and spacings, stirrups, least and most steel, and NBR 6118's skin bars): each note starts with the standard and a clause, they are notes, never a refusal, the numbers typed from handbooks and not the standard's text (EN 1992-1-1's are the recommended values, which a National Annex may change), so check one against a copy before relying on it; each standard refuses the other's parameter. `preset` names a `reinforcement_preset` of the host's kind, whose parameters stand for the ones not given here. `hosts` arms each of a list alike (up to 1000, and 20000 bars in all); if one refuses, none is armed, \
         and the refusal names it. Returns ids, count, hosts, removed, weight_kg and notes",
        reinforce_host,
    ),
    Command {
        id: "steel_list",
        label: ui_msg!("Steel List"),
        // The desktop's Steel List dialog answers BL (`BimApp::shortcut`), as a listed shortcut must.
        aliases: &["BL"],
        params: "{level?, ids?, coil_to?, stock_length?, path?} the steel list of the project's bars: each bar's mark (N1, N2, numbered inside its host: bottom \
                 bars first, bars drawn by hand last, bars of one grade, diameter and shape sharing one), its shape (the legs in mm and the angles it turns), \
                 and rows by host and mark with count, length, total length and weight. `level` is a level's name or id and `ids` hosts or bars (a host \
                 stands for its bars; none: the whole project). `coil_to` is the thickest diameter in mm that comes off a coil: its summary line has weight \
                 and count and no stock bars. `stock_length` (mm) adds `stock_bars` to each straight diameter's summary line and notes the pieces longer \
                 than it. `path` writes the rows as a .csv, or an .xlsx workbook for a path ending .xlsx. Reads the project; changes nothing. Returns \
                 rows (host, host_mark, level, mark, grade, diameter, shape, count, length, total_length, weight_kg, bars), summary (per grade and \
                 diameter: form bar or coil, count, total_length, weight_kg, stock_bars), totals and notes. `schedule` with `template` \
                 \"steel_list\" or \"steel_summary\" makes the same as a schedule in the project",
        run: bars::steel_list,
        undoable: false,
        menu: None,
        files: Files::Conditional,
    },
    Command {
        id: "cut_plan",
        label: ui_msg!("Cut Plan"),
        aliases: &["CU"],
        params: "{stock_length, level?, ids?, kerf?, min_offcut?, coil_to?, path?} how many stock bars of `stock_length` mm to buy for the project's bars \
                 and which pieces go in which: each grade and diameter on its own, longest piece first into the stock bar whose free length is the \
                 smallest that holds it (best fit decreasing; it claims no optimum). There is no default `stock_length`: it is a purchase, and the engineer \
                 says it. `kerf` (mm, 0) is what a cut wastes; `min_offcut` (mm, 0) is the shortest leftover worth keeping, which is not counted as waste; \
                 `coil_to` is the thickest diameter in mm that comes off a coil and is not planned in stock bars. `level` and `ids` pick the bars as in \
                 `steel_list`. A piece longer than a stock bar is a note, not a plan: a lap is design. `path` writes the patterns as a .csv or an .xlsx \
                 workbook. Reads the project; changes nothing. Returns diameters (grade, diameter, stock_bars, pieces, used_mm, waste_mm, waste_percent, \
                 bought_kg, used_kg, reusable_offcuts, patterns: count, pieces {host_mark, mark, length, ids}, offcut), coil, totals and notes",
        run: bars::cut_plan,
        undoable: false,
        menu: None,
        files: Files::Conditional,
    },
    Command {
        id: "quantities",
        label: ui_msg!("Quantities"),
        // The desktop's Materials page answers QT (`BimApp::shortcut`), as a listed shortcut must.
        aliases: &["QT"],
        params: "{level?, ids?, by?, categories?, path?} what the project's beams, columns, structural columns, footings, strip footings and floors \
                 come to in concrete (`volume_m3`), formwork (`formwork_m2`) and steel (`rebar_kg`, the bars that name the member as their host, \
                 and `rebar_ratio`, kg per m³ of its concrete): by level, in elevation order, and by category. `level` is a level's name or id \
                 and `ids` are members (none: the whole project); `categories` names some of beam, column, structuralcolumn, footing, stripfooting \
                 and floor. `by` is a project parameter's name: each level and category is split by its value (up to 1,000 values), so \
                 cast-in-place, precast and the rest are told apart. Bars that name no host are a line of their own on their level, so the steel \
                 is the steel list's. The rules are BIMCraft's own and are written in the notes: a beam is counted between its concrete columns' faces \
                 and loses the thickness of a structural floor on each side that floor covers; a column stops at the floor over it; a floor's forms \
                 are its soffit net of what carries it and its free edges. A steel section is weighed under Weight and is not here. `path` writes \
                 the rows as a .csv or an .xlsx workbook. Reads the project; changes nothing. Returns rows (level, category, value with `by`, \
                 count, volume_m3, formwork_m2, rebar_kg, rebar_ratio, formwork_ratio), levels (the same per level, with its id), total and \
                 notes. `schedule` with `template` \"materials_summary\" makes the same, without `by`, as a schedule in the project",
        run: quantities::quantities,
        undoable: false,
        menu: None,
        files: Files::Conditional,
    },
    edit_files(
        "takeoff",
        ui_msg!("Material Takeoff"),
        &[],
        "{id?, name?, category?, categories?: [wall, floor, roof, ceiling], by?: material|layer|type, waste?: percent, level?, path?} \
         a material takeoff: the layers of the walls, floors, roofs and ceilings of `categories` (none: all four) in rows, each \
         material's net area (`area_m2`), volume (`volume_m3`) and mass (`mass_kg`, by its density or, for a sheet, its mass per m²) \
         and the measure it is bought in with `waste` percent added (`total`, `unit`). `by` groups them: `material` sums the whole \
         project by material, `layer` by material, thickness and function, `type` by each construction type's layers. `level` counts \
         one level. The area is the element's net surface area from the model (openings and shafts taken out, a slope measured along \
         it), never its plan area; nothing is deducted twice. A layer with no material, a material with no density and an area that \
         can't be worked out are warnings, and their rows hold no quantity rather than a zero. A framed wall, floor or roof adds its \
         studs, joists or rafters as the framing type lays them out: each member's section by its cut length by its plies is timber's \
         volume and mass, and its row has no area. Without `id` or an existing `name` it \
         makes the view, which goes on a sheet with `place` and prints as a schedule; the rows are worked out from the model each time \
         it is drawn, so an edit changes them. `path` writes the rows as a .csv, or an .xlsx workbook for a path ending .xlsx. Returns \
         id, name, categories, by, waste, columns, rows (level, category, type, material, thickness, function, area_m2, volume_m3, \
         mass_kg, waste, total, unit, note, ids), totals and warnings",
        takeoff,
        Files::Conditional,
    ),
    other_files(
        "refresh_takeoff",
        ui_msg!("Refresh Takeoff"),
        "{id?, name?, path?} a material takeoff's rows worked out again from the model, as they stand now: the numbers a takeoff \
         gives, without changing the project (it is always worked out from the model as it is). `path` writes them as a .csv or an \
         .xlsx workbook. Returns the same as `takeoff`",
        refresh_takeoff,
        Files::Conditional,
    ),
    edit(
        "reinforcement_preset",
        ui_msg!("Reinforcement Presets"),
        &[],
        "{name?, kind?: beam|column|footing|floor, params?, rename?, delete?: true} a named set of the parameters `reinforce` takes for \
         one kind of host (`params`: its `cover`, `grade`, `grade_stirrup`, `clearance` and what its kind takes, and not `host`), kept in \
         the project; `reinforce` with `preset` takes it and lets what is given with it replace its own. Without `name`, lists them. \
         It is not checked against any host until it arms one",
        reinforcement_preset,
    ),
    edit(
        "rebar_detail",
        ui_msg!("Reinforcement Detail"),
        &["DD"],
        "{host | hosts, stations?, scale?, list?, sheet?, replace?} the detail drawing of reinforced beams, columns, footings and floors \
         (`hosts` up to 1,000): one view for each, named in the project's language, which goes on a sheet and prints with it. It draws a \
         beam's elevation, or a column's standing up, with every set of bars (bars that are copies one step apart: the stirrups of a zone, \
         a row of bottom bars) tagged `N2 7 ø5 c/10 C=118` (mark, count, diameter in mm, spacing where the bars spread across the \
         picture, cut length, in the project's unit), its length and each zone of stirrups dimensioned, a section at each of `stations` \
         (mm along the member, up to 6; none: a beam's the middle of each zone of stirrups, a column's the foot, middle and head of its \
         stirrups) at twice the scale; a footing or a floor is drawn in plan, each set tagged with its spacing, a footing with its \
         section along its first axis under it, and they take no stations. Unless `list` is false, the steel list of the member comes \
         under it with each bar's shape sketched. It is drawn from the member and its bars as they are, so reinforcing it again changes \
         it. `scale` is its 1 : n (50). `sheet` (a number or id) places it there. A member that has a detail keeps it, its name and its \
         place, and takes the values given; `replace` first sets them back to the defaults. A member with no bars is refused: \
         `reinforce` it first. Returns views (id, name, host, scale, stations, list, sets: mark, layer, diameter, grade, count, spacing, \
         length, tag, ids) and, with `sheet`, viewports",
        rebar_detail::rebar_detail,
    ),
    edit(
        "demand_factors",
        ui_msg!("Demand Factors"),
        &[],
        "{class?, factor?, delete?: true} the project's demand factors by classification: the share (above 0 up to 1) of the load of the \
         circuits of a `class` (lighting, receptacle…, as their devices' connectors name it) that counts in a board's demand load and \
         its panel schedule, on top of each circuit's own `demand_factor`. A class with none counts whole. Without `class`, lists them",
        demand_factors,
    ),
    edit(
        "panel_schedule",
        ui_msg!("Panel Schedule"),
        &[],
        concat!(
            "{panel: id, name?, template?: branch|list, show_spare?, show_space?, phase_columns?, scale?, notes?} makes the panel schedule \
             (quadro de cargas) of a distribution board: a view that goes on a sheet with `place` and prints with it, listed in the Project \
             Browser and by `inspect`. It has the board's header (system, voltage, phases, mains, level), a row for each of its slots (`Max \
             #1 Pole Breakers`; a circuit takes the slots `number`, `number`+2… for as many poles, each on a phase, A B C repeating every two \
             slots), a spare (a breaker with no device) and a space (a slot no circuit takes) drawn differently, the load by classification \
             (the project's `demand_factors` applied) and by phase (the phases add up to the board's load, the current of a phase its \
             demand over the phase voltage), and `notes`. `template` is the branch panel's two columns or a list; `show_spare` and \
             `show_space` (true) show the rows; `phase_columns` (true) a column for each phase; `scale` (1) how large it comes out. ",
            "{id, ...the same} changes it; {id} alone returns what it says. Edited in the view: {id, circuit: id, description?, breaker?, \
             phase?: A|B|C, demand_factor?, slot?} changes the circuit (`description` its name, `breaker` its rating, `phase` moves it to the \
             first free slots that start on that phase, `slot` to that number) and the totals follow; {id, slot, mark: spare|space, poles?} \
             makes a slot a spare (a breaker with no device) or a space (an empty breaker taken away); one with devices on it is refused. \
             A refusal changes nothing"
        ),
        panel_schedule,
    ),
    edit(
        "print_set",
        ui_msg!("View/Sheet Set"),
        &[],
        "{name?, views?: [id, GUID, view name or sheet number, …], add?: [...], remove?: [...], rename?, delete?: true} a print set, as Revit's View/Sheet \
         Set: a named list of views and sheets (plans, sections, elevations, 3D views, schedules and sheets, any mix) printed or \
         exported together, in the order given. `views` gives the whole list (a new set needs it, empty or not), `add` and \
         `remove` change it. A view deleted leaves every set. Without `name`, lists the sets, each its views' ids and titles",
        print_set,
    ),
    edit(
        "publish_set",
        ui_msg!("Publisher"),
        &[],
        "{name?, folder?, folders?: [{name, entries: [{print_set, format, name?, combine?, options?}]}], overwrite?: true, timings?, rename?, \
         duplicate?, delete?: true} a publishing set, the Publisher's preset: folders that hold print sets (`print_set`), each \
         written as a `format` (an id or an extension from `export_formats`). A print set may be in a folder once for each \
         format. `folder` is where the set is written: beside the project's file unless absolute. A folder's `name` is under \
         it (a `/` nests, none is the destination itself). An entry's `name` is its files' template (the tokens `export` \
         takes, and `{PrintSet}`, `{PublishSet}`, Project Information's fields as `{Project Number}`, `{Client Name}`…, and \
         any project parameter by its name); `combine` names the one file all of the set's views go in (PDF); `options`: \
         {page?, pdf?, quality?, ifc_origin?} as `export` takes them. `folders` gives them all (a new set may have none); \
         `duplicate` makes a copy of `name` called that. A print set deleted leaves every folder. Without `name`, lists the \
         sets. `timings` records completed entry exports, each with folder, print_set, format and time \
         {started_ms, ended_ms, duration_ms}. `publish` writes one",
        publish_set,
    ),
    edit(
        "voltage",
        ui_msg!("Voltage Definitions"),
        &[],
        "{name?, nominal?, min?, max?, rename?, delete?: true} a voltage of the project's electrical settings, in volts: `nominal`, and the \
         band a device may read within, `min` to `max` (10 per cent either way unless given). Without `name`, lists them. A voltage a \
         distribution system names cannot be deleted; renamed, the systems follow",
        voltage,
    ),
    edit(
        "distribution_system",
        ui_msg!("Distribution Systems"),
        &[],
        "{name?, phases?: 1|2|3, wires?, l_l?, l_n?, l_g?, ground?, rename?, delete?: true} a distribution system of the project's \
         electrical settings. `wires` counts the line conductors and the neutral, not the protective one (3 phases: 3 or 4). `l_l`, `l_n` \
         and `l_g` name the voltages between two lines, a line and the neutral, and a line and earth (at least one; `l_l` from 2 phases; with 3 \
         phases `l_l` is about 1.73 times `l_n`), each a `voltage` of the project; \"\" takes one away. `ground` is the earthing: TN-S, TN-C, \
         TN-C-S, TT or IT. A voltage the project lacks is refused, and the refusal lists the ones it has. Without `name`, lists them",
        distribution_system,
    ),
    edit(
        "wire_type",
        ui_msg!("Wire Types"),
        &[],
        "{name?, material?: copper|aluminium, temperature?, insulation?, note?, sizes?: [{section, ampacity, label?}], rename?, delete?: true} \
         a wire type of the project's electrical settings: a conductor's `material`, working `temperature` (°C) and `insulation`, and \
         its table, `sizes`: the `section` of each row in mm² (smallest first, never less than the row before) and the `ampacity` it \
         carries in amperes, with a `label` for how its standard names it (12 AWG). Giving `sizes` replaces the table. `note` says where the \
         ampacities come from. Without `name`, lists them",
        wire_type,
    ),
    edit(
        "panel",
        ui_msg!("Panel"),
        &[],
        "{id?, distribution?, mains?, slots?, supply_from?} the electrical data of a distribution board, an equipment component: \
         `distribution` one of the project's distribution systems (`distribution_system` lists them), `mains` the main breaker in \
         amperes, `slots` how many single-pole breakers it takes (Max #1 Pole Breakers) and `supply_from` the board that supplies it, \
         by id or GUID: boards make a tree, and a supply loop is refused. What isn't given stays; \"\" takes one away. Without `id`, \
         lists the boards with what each feeds. A board's `12 circuits`, `24 circuits` and `36 circuits` are its size, not its slots",
        panel,
    ),
    edit(
        "coordinates",
        ui_msg!("Coordinates"),
        &[],
        "{base?: [x,y,z], survey?: [x,y,z], move?: point|system, acquire?: link or CAD id, reset?: true} the project's \
         coordinates. `reset` puts the active location back on the internal origin (shared coordinates the file's own) and both \
         points on it, and pins every link placed by base points or shared coordinates by hand where it stands, so none moves. `acquire` takes \
         the shared coordinates of a link (its id; a BIMCraft project or an IFC file) or of a CAD drawing placed in the \
         project (its coordinates taken for the map's) where it stands now, as Revit's Acquire Coordinates: this project's active \
         location is solved so that the link's origin has the link's map coordinates here and its true north agrees. Without parameters, reports them: the \
         internal origin, the Project Base Point and the Survey Point, each `internal` (the file's own mm, where geometry is) and \
         `shared` (the active location's map coordinates, mm), the `active` location and every location. `base` moves the Project \
         Base Point, the reference elevations and spot coordinates measure from; it moves no geometry. `survey` moves the Survey \
         Point: `move: point` (the default) moves it alone, so the building stays where it is in the world and the point's shared \
         coordinates change; `move: system` carries the shared system with it, so it keeps its shared coordinates and the building \
         moves in the world",
        coordinates,
    ),
    edit(
        "location",
        ui_msg!("Location"),
        &[],
        "{name?, east?, north?, elevation?, latitude?, longitude?, angle?, scale?, crs?, rename?, activate?: true, delete?: true, \
         shift?: [de, dn, dz]} a named site of the project (Revit's), one position of the building in the shared coordinates: \
         the Survey Point's shared `east`, `north` and `elevation` (mm), or its `latitude` and `longitude` through the site's map \
         system, the `angle` from project north to true north (degrees, east positive) and the `scale` from ground to grid (1 \
         unless a map projection's; heights are not scaled), and its map system (`crs`, as `georeference` takes it). The active \
         site is the georeference; the others are kept beside it, each where it would put the project. A new one starts as a \
         copy of the active one. `activate` makes it the active one, the georeference. `shift` adds to its east, north and \
         elevation, or to every site's when no `name` is given (the survey says the site is 5 m higher: shift [0, 0, 5000]). The \
         active site can't be deleted. Without `name` or `shift`, lists them",
        location,
    ),
    edit(
        "specify_coordinates",
        ui_msg!("Specify Coordinates at a Point"),
        &["CP"],
        "{at: [x,y,z] | [x,y], on?, level?, east, north, elevation, angle?} sets the active site so that internal point `at` \
         has the shared coordinates given (mm), turned to `angle` (degrees from project north to true north, east positive) when \
         given. A point picked in plan, `at: [x, y]`, takes its height from `on`, the element picked: a wall's bottom, a floor's, \
         roof's or ceiling's top there; else from `level` (the lowest by default): the top of what stands on it there, else the \
         level",
        specify_coordinates,
    ),
    edit(
        "rotate_project_north",
        ui_msg!("Rotate Project North"),
        &["TN"],
        "{angle?: degrees, true_north?: true, about?: [x, y]} turns the whole model `angle` degrees counter-clockwise about \
         `about` (default the Project Base Point), as Revit's Rotate Project North: every element that has a place in plan, \
         the Project Base Point and the Survey Point, and links placed by hand or by base points; and turns every location's \
         angle back by as much, so nothing moves in the world, only the project's axes. `true_north: true` turns it by the \
         active location's angle, so project north is true north. Returns the `angle` turned and the elements `rotated`",
        rotate_project_north,
    ),
    other(
        "convert_coordinates",
        ui_msg!("Convert Coordinates"),
        "{points: [[x,y,z], …], from: internal|base|shared|wgs84, to: internal|base|shared|wgs84, location?} each point from one \
         frame to another, mm: `internal`, the file's own, where geometry is; `base`, from the Project Base Point; `shared`, the \
         map coordinates of the active site (or of the site `location` names); `wgs84`, [longitude, latitude, elevation mm], \
         through the site's map system (its `crs`, a projected EPSG code). Returns points",
        convert_coordinates,
    ),
    edit(
        "column",
        ui_msg!("Column"),
        &["CL"],
        "{at: [x,y], type?, angle?, level?, top_level?, top_offset?, height?, base_offset?, attach_top?, attach_base?} a column, \
         its width along `angle` degrees; up to the next level, or `height` mm tall, or up to `top_level` (`top_offset` mm above \
         it). `attach_top`, `attach_base`: a roof or floor (id) its top follows from below, or its base stands on, as a wall's do",
        column,
    )
    .menu("Architecture > Column"),
    edit(
        "structural_column",
        ui_msg!("Structural Column"),
        &["CL"],
        "{at: [x,y], type?, angle?, level?, top_level?, top_offset?, height?, base_offset?, attach_top?, attach_base?} a column of \
         the structure, as `column` makes one but in its own category with its own types (`type` with category structural column): \
         up to the next level, or `height` mm tall, or up to `top_level`, with `column`'s `top_offset`, `attach_top` and \
         `attach_base`. CL is `column`'s too; on the desktop's Structure tab it is this one",
        structural_column,
    ),
    edit(
        "footing",
        ui_msg!("Isolated Footing"),
        &["FI"],
        "{at: [x,y], type?, thickness?, offset?, angle?, level?} an isolated (pad) footing, its plan the type's (category \
         footing), `thickness` mm thick (400) with its top `offset` mm over the level (0: at it), so it hangs below",
        footing,
    ),
    edit(
        "beam",
        ui_msg!("Beam"),
        &["BM"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a beam for each \
         segment of the points: its section the type's (category beam: `width` across, `depth` deep, or round), its `justify` \
         line (top by default) `offset` mm over the level at its start (0: at the level, so it hangs below) and `end_offset` at \
         its end (the same: level), for a single segment; `system` names the system it belongs to. It slopes up to 75°",
        beam,
    ),
    edit(
        "strip_footing",
        ui_msg!("Wall Footing"),
        &["FW"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, system?} a continuous footing under a wall for each segment of the \
         points, its section the type's (category stripfooting), its top `offset` mm over the level (0: at it)",
        strip_footing,
    ),
    edit(
        "pipe",
        ui_msg!("Pipe"),
        &["PI"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a pipe for each \
         segment of the points: its section the type's (category pipe: round, `width` the outside diameter), its `justify` line \
         (centre by default) `offset` mm over the level at its start (0: at the level) and `end_offset` at its end (the same: level), \
         for a single segment, so a drain falls and a riser rises; the same point twice and two heights make one stand upright. \
         `system` names the system it belongs to (\"Água fria\", \"Esgoto\")",
        pipe,
    ),
    edit(
        "duct",
        ui_msg!("Duct"),
        &["DU"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a duct for each \
         segment of the points: its section the type's (category duct: `width` across by `depth` deep, or round, `width` the \
         diameter), its `justify` line (centre by default) `offset` mm over the level at its start (0: at the level) and \
         `end_offset` at its end (the same: level), for a single segment; the same point twice and two heights make one stand \
         upright. `system` names the system it belongs to (\"Supply air\", \"Exhaust\")",
        duct,
    ),
    edit(
        "conduit",
        ui_msg!("Conduit"),
        &["CN"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a conduit (eletroduto) \
         for each segment of the points, as `pipe` lays them: round, `width` its outside diameter; `system` names its circuit",
        conduit,
    ),
    edit(
        "cable_tray",
        ui_msg!("Cable Tray"),
        &["CT"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a cable tray (eletrocalha) \
         for each segment of the points, as `pipe` lays them: its section the type's `width` across by `depth` deep",
        cable_tray,
    ),
    edit(
        "wire",
        ui_msg!("Wire"),
        &["EW"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a wire (condutor) for \
         each segment of the points, as `pipe` lays them: round, `width` its outside diameter; `system` names its circuit",
        wire,
    ),
    edit(
        "down_conductor",
        ui_msg!("Down Conductor"),
        &["DC"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a down conductor \
         (condutor de descida, NBR 5419) for each segment of the points, as `pipe` lays them: round, or a flat strip; the same point \
         twice and two heights make one stand upright down a wall; `system` names the protection system it belongs to",
        down_conductor,
    ),
    edit(
        "ground_conductor",
        ui_msg!("Earthing Conductor"),
        &["GC"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} an earthing conductor \
         (condutor de aterramento, the ring or mesh of NBR 5419) for each segment of the points, as `pipe` lays them, usually under \
         the level (a negative `offset`)",
        ground_conductor,
    ),
    edit(
        "cabling",
        ui_msg!("Cabling"),
        &["CB"],
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} structured cabling \
         (cabeamento estruturado, NBR 14565) for each segment of the points, as `pipe` lays them: round, `width` the cable's outside \
         diameter; `system` names the link or the network it belongs to",
        cabling,
    ),
    edit(
        "stair",
        ui_msg!("Stair"),
        &[],
        "{start: [x,y], end?: [x,y] | angle?, level?, top_level?, height?, width?, riser?, tread?, landings?: [{at, turn?, winders?, balance?, length?, width?}, …], \
         line?, offset?, path?, spiral?, sketch?, type?, multistorey?, base_offset?, top_offset?, lock_going?, railings?} a stair from the middle of its first riser at `start`, climbing toward `end` (or `angle` degrees) up to the next level: \
         as many risers as keep each at most `riser` mm, treads `tread` deep (the project's building code's, 180 and 280 with \
         none: `building_code`), `width` wide (1000). One straight \
         run, as long as that makes it (`landings`: \"auto\" gives it the landings its code says are due, straight on); or with landings (each as deep as the stair is wide) after `at` risers, the next run \
         going on as `turn` says: 0 straight on, 90 or -90 turned left or right (or any angle from 5 to 135, the runs sharing the \
         turn's inside corner), 180 or -180 back beside it, to its left or right. \
         A turn with `winders` (1 to 30) has no landing: that many treads fanned round its inside corner, each a riser above the \
         last; a code that does not allow them still builds them, and `stair_check` says so. With `balance` (treads), the winders run that \
         many treads into the flight on each side, and those treads and the winders are redrawn as steps equal along the walk line \
         and along the inside string, so none comes to a point. \
         A landing is `length` deep along the run that climbs onto it (0 or none: as deep as the stair is wide), and the run \
         after it is `width` wide (0 or none: as wide as the run before), after a landing straight on, square or back. \
         `line` says which line of the stair `start` is on, \"left\", \"centre\" (as it is with none) or \"right\" looking up it, \
         and `offset` moves the stair that far to the left of the line: the line stays when the width changes. \
         With `spiral`: {radius, sweep?}, the stair winds about a centre `radius` from its middle line, to the left of its first \
         riser looking up (to the right when negative): every tread a winder, as deep on the middle line as `tread`, or turning \
         `sweep` degrees in all; a spiral has no landings. \
         `type` names its stair type (`type` with category stair: `waist` for a slab under its steps, a monolithic stair; \
         else `tread_thickness`, `riser_thickness`, `nosing`, and `stringer_width` by `stringer_depth` for stringers down its \
         sides; `profile` \"square\" or \"slanted\", a monolithic stair's riser leaning back from the tread's front edge by \
         `nosing`; `start_tread` and `end_tread` true to begin with a tread level with the floor before the first riser, and \
         to end with one level with the floor above after the last (else, as it starts, with a riser); `carriage_width` by `carriage_depth` for a stringer down the middle under the treads; `post`, the diameter of a \
         spiral's post at its centre; `material` for its structure; `tread_cover`, `riser_cover`, `cover_nosing` and `cover_side` for finishes laid \
         over it, of `cover_material`, a riser measured finish to finish; `numbers` true to number its treads in plan; `line_visible` and `line_hidden` the line styles its plan draws what shows and what is hidden in, Medium Lines and Hidden Lines when not given; `fill` a fill pattern for what shows; `construction` \"monolithic\", \"stringers\", \"carriage\" or \"treads\", what carries the treads \
         (none: read from the sizes it has); `landing_stringers` true to run a stringed stair's stringers round its landings too; \
         `finish_profile` \"square\", \"rounded\", \"chamfered\" or \"bullnose\", the front edge of the tread finish; `arrow` \
         \"open\", \"filled\", \"hollow\", \"tick\" or \"none\", the head of the walk line in plan; `walk_start` \"none\", \"dot\" or \
         \"circle\", the mark at its foot; `cut_mark` \"zigzag\", \"double\", \"straight\" or \"wave\", the break mark; `walk_rounded` true to round the \
         walk line's corners at a landing); with none it is solid down to its level. \
         With `path`: [{to: [x,y], landing?, arc?, winders?, width?}, …] the stair is drawn along a line from `start`, segment after \
         segment: each on `to` a point, a flight of steps or with `landing` a landing as long as the segment, straight or with \
         `arc` an arc turning through that many degrees (left, or with a minus right), and with `width` as wide as that, not \
         as the stair. A flight has a tread every `tread` of its \
         length; the last flight has the risers left over, however long it is drawn, and what is drawn past the top is left \
         out. Where two flights meet at a corner, the corner is a landing, or with `winders` on the second, winders. A stair \
         with a `path` has no `landings`: its location line (`line`, `offset`) is the path. \
         `edges`: [{landing, normal, by}, …] moves edges of its landings that no step stands on (the free end of a          landing, its outer side): of the `landing`th landing from the foot (0 first), the edge facing `normal` degrees round          from the way the stair starts, `by` mm outward (negative, inward).          With `sketch`: [{riser: [[x,y],[x,y]], outline?: [[x,y],…]}, …] the stair is drawn by hand and needs no `start`: each \
         riser a line from its left end to its right, from the first up, as many risers as are drawn; the tread after a riser \
         is the ground between it and the next, or its `outline` (a landing round a corner). `stair_check` measures what is drawn. \
         `base_offset` stands its foot that far below its level, `top_offset` its top that far below its `top_level` (a stair \
         stopping short of it, as one drawn and finished before its top; negative, above). \
         `lock_going` (true as it starts): drawn along a `path`, every tread `tread` deep; false, each flight's treads stretch or \
         shrink inside the rules so it ends where it was drawn. \
         `multistorey`: with a `top_level` several levels up, it is the stair of its first storey and stands again on each \
         level on the way, each storey with the risers its own height asks and the landings after the same share of them; \
         `stair_check` says how far the storeys' risers differ. \
         With `railings`, a railing down each side too",
        stair,
    )
    .menu("Architecture > Stair"),
    edit(
        "ramp",
        ui_msg!("Ramp"),
        &[],
        "{start: [x,y], end?: [x,y] | angle?, level?, top_level?, height?, width?, slope?, landings?: [{at, turn?}, …], railings?} a ramp \
         from the middle of its foot at `start`, climbing toward `end` (or `angle` degrees) up to the next level, or `height` mm, \
         `width` wide (1200), at `slope` percent (8.33, 1 in 12), as long as that makes it; with landings `at` mm up, turning \
         as a stair's do, and with `railings`, a railing down each side. Solid down to its level. Or {start, path: [{to: [x,y], \
         landing?, arc?, slope?}, …]}: drawn along a line from `start`, each segment a flight (at its own `slope`, else the \
         ramp's) or a `landing`, straight or an `arc` turning so many degrees (left; right with a minus), climbing as high as \
         its flights rise. Or {sketch: [lines], runs: [[[x,y],[x,y]], …]}: sketched, its two sides as sketch lines and its run \
         lines in `runs` (or sketch lines with `style` \"ramp run\"): the first its start, the second its end, and each two more \
         a landing between them; its flights share its height. `flipped` makes any ramp climb the other way",
        ramp,
    )
    .menu("Architecture > Ramp"),
    edit(
        "railing",
        ui_msg!("Railing"),
        &[],
        "{host: a stair or a ramp, side?: left|right, type?} | {path: [[x,y],…], level?, base_offset?, hosts?: [id,…], type?} a \
         railing along the stair's or the ramp's sides (both, or the one going up it on `side`), 50 mm in from its edges and \
         climbing with it, going where it goes; or along `path`, `base_offset` mm above the level, or above the stairs, ramps \
         and floors in `hosts` where it passes over them (see `railing_hosts`). Its type stacks its rails, posts, balusters and \
         panel over what it runs along",
        railing,
    )
    .menu("Architecture > Railing"),
    edit(
        "railing_hosts",
        ui_msg!("Railing Hosts"),
        &[],
        "{id, add?: [id,…], remove?: [id,…]} the stairs, ramps, floors, roofs and toposolids railing `id` follows: where its line passes over \
         one it stands on that one's top (the stair or ramp it is made along first, then the rest in the order added), and \
         where over none it keeps the height it had last. Removing the stair or ramp it is made along keeps its line where it \
         is, as a path. Returns {hosts: [id,…]}",
        railing_hosts,
    ),
    edit(
        "railing_part",
        ui_msg!("Railing Part"),
        &[],
        "{id, part?: {kind: rail|post|baluster|panel, name?, index}, parts?: [part, …], exclude?, height?: mm|null, extend_start?, \
         extend_end?, material?: name|null, params?: {name: value|null}, reset?} changes one part of railing `id` (or each of \
         `parts`) apart from its type: `exclude` leaves it out (true) or puts it back; `height` is a post's or a baluster's \
         from its bottom (null: its type's); `extend_start` and `extend_end` run a rail on, level, past its ends, on top of \
         what its type says; `material` is its own (null: its type's); `params` its values of the project's instance \
         parameters for its category (railingrail, railingpost, railingbaluster, railingpanel); `reset` takes every change \
         off it first. A part is the `index`th of its type's part `name` along the railing (a rail's pieces, a post's or a \
         baluster's places, a panel's bays). Returns {parts: [{kind, name, index, category, ifc, material, excluded, …}]}, \
         every part the railing has; with no change, only that",
        railing_part,
    ),
    edit(
        "roof",
        ui_msg!("Roof"),
        &[],
        "{level?, boundary?: [[x,y],…], courtyards?: [[[x,y],…],…] | sketch?: [[[x,y],[x,y]],…], slope?, slopes?: [degrees, …], overhang?, gables?: [edge, …], gable?, offset?, \
         extrusion?, openings?: [[[x,y],…],…], join?, type?} a roof on `level` (by default the one above the lowest), its \
         base `offset` mm above it. Over the walls of the level below, `overhang` mm (500) past their faces; over an explicit \
         `boundary` or `sketch`, eaves `overhang` mm (0) beyond the drawn wall line, the base at it. Round any `courtyards` \
         (holes in it, inside it and apart, with eaves of their own; over the walls, by \
         default each loop of them standing free inside, joined to none of the outer ones and with no room in it): flat \
         at `slope` 0, else every edge sloping up at `slope` degrees (30), hips, valleys and ridges where the slopes meet, \
         but the edges in `gables` (edge i runs from point i to the next, the courtyards' edges numbered on after the \
         boundary's) left upright, gable ends; `gable` leaves a rectangle's short ends upright. `slopes`: a slope in \
         degrees (up to 75) for each edge, numbered as `gables` are, 0 for an edge that takes `slope`; none, every edge \
         does; the eaves stay level and an edge in `gables` stays upright whatever its slope. A `sketch` line may carry \
         a `slope` for the edges along it and `defines_slope` (false makes them upright, true slopes them), overriding \
         the gable choice there. At least one edge of a pitched roof must slope. Or with `extrusion` {line: \
         [[x,y],[x,y]], profile: [[along, up],…], from?, to}: its underside's profile in the upright plane through `line`, \
         along it from its start and up from the base, swept square to it from `from` (0) to `to` mm to its left. \
         `openings` are holes through it in plan; with `join`, a roof it runs into, it ends where it meets that one's top",
        roof,
    )
    .menu("Architecture > Roof"),
    edit(
        "dormer",
        ui_msg!("Dormer"),
        &[],
        "{host, at: [x, y], width?, height?, slope?, window?, type?} a dormer on roof `host`, its front wall across the \
         slope through `at`: walls of `type` `width` mm (1600) apart, standing on the roof and `height` mm (1200) tall at \
         the front, under a gable roof of its own sloping `slope` degrees (30) that runs back into the host; the host open \
         under it, and with `window` (a window type) a window in its front. Replies with its roof, walls and window",
        dormer,
    )
    .menu("Architecture > Dormer"),
    edit(
        "dimension",
        ui_msg!("Aligned Dimension"),
        &["DI"],
        "{refs: [ref, …], at: [x, y], level?, view?, ceiling?, kind?: aligned|linear|angular|radial|diameter|arc_length, orient?: \
         horizontal|vertical} `level` is the plan it is in: a level's, a plan view or a detail of a plan; `ceiling: true`, that \
         plan's reflected ceiling plan rather than its floor plan. With a section/elevation `view`, `at` is [along, height] \
         and aligned/linear dimensions take explicit references: levels, grids perpendicular to the view line, detail lines \
         of that view, and what the view sees edge on of walls, floors, ceilings, columns, doors and windows: `face: top` or \
         `bottom` (a floor's or a ceiling's faces, a wall's top and base, a door's or window's head and sill, a column's top \
         and base; not of a sloped or shaped floor, a wall or a column attached to what is over or under it, or a profiled \
         wall), and their upright faces, ends, jambs and centre lines that stand square to the view line; constraints and \
         driving values are not yet supported. \
         aligned (the default): the distances between parallel references, along a line through `at` \
         (between points, along the first two; points and lines, square to the lines); linear: the same with its line \
         horizontal or vertical as `orient` says, or without one as `at` lies: east or west of the points, vertical, else \
         horizontal (its lines must run square to it); angular: the angle between two references that meet, on the side \
         of `at`; radial: a round column's, curved wall's, circle's or arc's radius, toward `at`; diameter: the same \
         across, through its centre; arc_length: how long a curved wall's centre line or face, or an arc, is along it \
         (all of it, or with two point refs after it, between them), its line an arc through `at`. With `id`, it edits that \
         dimension instead: `refs` replaces them (two at least, no duplicates; its locks and segment texts follow the pairs \
         of references they were on, and those of a pair gone are dropped), `at`, `kind`, `orient`, `type`, its text and \
         `equality` change when given; a dimension Align locked can't be edited until its lock is taken off. A ref is {id, face?}: a wall's centre (the default), left or right face (of its \
         start-to-end direction), start or end; a door's or window's centre, or its jamb toward its wall's start or end; \
         a column's or structural column's centre line along its angle (the default; west to east at angle 0), `across`, \
         its centre line square to that (south to north), its left or right face (of its angle's direction: north or \
         south), or its start or end cap (west or east); a round column has only its two centre lines (radial: its edge); \
         a grid's line; a straight detail line, or its start or end (radial: a circle or an arc of one); a component's \
         reference planes that stand upright and are a reference, where it stands: its centre line along it (the default, \
         its family's Center (Front/Back)), `across` (Center (Left/Right)), or any other plane of its family by its GUID, \
         `face: {plane: GUID}`. A linked model's element too: `{id, face?, link}`, `id` its GUID in the linked file and \
         `link` the link, or the id the views give it (from 100000000 up), which the dimension keeps as those; it is measured \
         where the link stands and follows it, is never locked or kept equal, and stays, undrawn, while the link isn't \
         loaded. With `point: \
         start|end`, {id, face?, point} is the point at that end of the line: a wall's centre line's end, a face's \
         corner, a column's corner or centre line's end, a grid's, a detail line's (of any shape) or a jamb's end. Or a \
         point [x, y] on one of those lines (for radial and diameter, on a round edge; for arc_length, on the arc), or \
         {endpoint: [x, y]}, the end of one nearest it, within 100 mm, found in the plan of `level` as it draws it: among \
         the walls and columns its cut plane passes through, whatever level they stand on (a column from a level below \
         that runs up through it too), their doors and windows, the grids, the components on its level (their \
         reference planes) and the plan's detail lines. It follows what it \
         measures",
        dimension,
    ),
    edit(
        "dimension_3d",
        ui_msg!("Aligned Dimension in 3D"),
        &[],
        "{refs: [ref, ref], at: [x, y, z], view?, type?} an aligned dimension in a 3D view (the default 3D view unless `view` \
         names another, by name or id), kept by the view and drawn in it and on a sheet that holds it: how far apart its two \
         references are, along a line through `at` moved square off them. A ref is {at: [x, y, z]}, a point of the model, or \
         {at, edge: [[x, y, z], [x, y, z]]}, a point on an edge, which it measures square to (from a point, to the edge's line; \
         between two parallel edges, how far apart they are). `type` is a dimension type, the aligned one's unless told. On the \
         desktop, Aligned Dimension (DI) in the 3D view runs it. Returns its id and its length",
        dimension_3d,
    ),
    edit(
        "text",
        ui_msg!("Text"),
        &["TX"],
        "{text, at: [x, y], view?, ceiling?, type?, angle?, leader?: [x, y], leader_kind?, override_format?, runs?: [{from, to, \
         bold?, italic?, underline?}, …]} a text note, its first line's top left at `at`, in a view by name or id: a level's \
         plan (the lowest by default; `at` in plan mm; `ceiling: true`, its reflected ceiling plan), a section or an elevation (`at` along its line from its start, and \
         up), or a sheet by number (`at` in paper mm). Lettered as its text `type` says (2.5mm unless told; `text_type` \
         lists and makes them: its font, its size, its border), turned `angle` degrees counter-clockwise; with `leader`, a \
         line to that point, `leader_kind` being how it runs there: `straight` (the default), `two_segment` (a shoulder \
         level with the note, its lettering's height long, then to the point) or `curved` (an arc bowing from that \
         shoulder's corner). Lines break at \\n. With `override_format`, each run makes characters `from` up to `to` \
         (counted in characters, a line break one) bold, italic or underlined (true), or not (false), whatever the type \
         says; they stay when the type changes, and `modify` with a new `text` alone keeps them on what didn't change. Font \
         and size are the type's",
        text_note,
    ),
    edit(
        "annotation",
        ui_msg!("Annotation Symbol"),
        &[],
        "{family, type?, sheet? | view?, at: [x, y], angle?, mirrored?, params?: {parameter: value}} an annotation \
         family's type placed in a sheet or a flat view: a level's plan, a plan view, a ceiling plan, a section, an \
         elevation or a detail view. `family` must be of category `annotation`; `type` is its first unless told. `at` is \
         in the view's own terms: paper mm on a sheet, plan mm in a plan, along the section's line and up in a section or \
         an elevation. Its `scale_with_view` option decides whether its millimetres are the paper's and grow with the view \
         (1 × 1 at 1:100 is 100 × 100 in the model) or the model's and stay as they are; its `text_upright` option keeps \
         its labels horizontal when the instance turns, and `text_rotates` turns them with it but flips a half-turn back. \
         `params` sets its instance parameters. Returns {id, family, type, view, sheet, at, size, scale_with_view, \
         text_upright, text_rotates}",
        annotation,
    ),
    edit(
        "table",
        ui_msg!("TextTable"),
        &[],
        "{id?, sheet?, view?, at: [x, y], columns?: [{heading, width?, align?}], rows?: [[text | {value, source}]], \
         merges?: [{row, col, span}], style?, title?, width?} a table on a sheet (paper mm) or in a view: columns with \
         widths (0: as wide as its cells) and alignment, rows of literal text or sources — {parameter: name}, \
         {schedule: name, field, total?} or {formula: \"{Column} * 1.05\"} — cells merged to the right, and a title. With \
         `id` it edits the table named; `refresh_table` reads its sources again. Returns its id and size",
        table_note,
    ),
    edit(
        "legend",
        ui_msg!("Legend"),
        &[],
        "{id?, sheet?, view?, at: [x, y], category, types?: [name], columns?: [heading | {heading, width?, align?}], \
         title?, width?, style?} a legend of a category's types: a sample beside each name, then the columns asked for \
         (Type, Thickness, Width, Height, Size, Material). None of `types`, every type of the category",
        legend_note,
    ),
    edit(
        "note_block",
        ui_msg!("Note Block"),
        &[],
        "{id?, sheet?, view?, at: [x, y], width?, items: [text], title?, style?} a numbered note block: one column, each \
         item numbered and wrapped at `width` mm; edited as a table with `table` and `refresh_table`",
        note_block,
    ),
    edit(
        "refresh_table",
        ui_msg!("Refresh Table"),
        &[],
        "{id | ids} read every table, legend and note block named again from the model: a legend's types, a note block's \
         items, and every cell's parameter, schedule total or formula. Returns the tables as they now read",
        refresh_table,
    ),
    edit(
        "text_type",
        ui_msg!("Text Types"),
        &[],
        "{name?, font?, size?, bold?, italic?, underline?, width_factor?, color?, border?, border_offset?, border_pen?, \
         like?, rename?, delete?: true} a text type of the project's: its `font`, any the system has, or one BIMCraft carries \
         (IBM Plex Sans, IBM Plex Mono, BIMCraft Lettering: single-stroke capitals); Arial, the default, letters on any system \
         (where it isn't installed, Liberation Sans, Arimo, Helvetica or the like stands in, else IBM Plex Sans), and a font a \
         file names that this system hasn't is stood in for likewise. Its capitals' height on paper (`size`, mm, 2.5 for a new \
         one), bold, italic and underlined or not (a family's own bold and italic faces where it has them), `width_factor` (1: \
         as the font draws it), its colour (\"#rrggbb\" or [r, g, b], black unless told), and whether a border is drawn round \
         its notes, `border_offset` mm on paper out from their text (where a leader starts too; 1), in pen `border_pen` (0 to \
         16; 1). A new one starts as `like` says, or as 2.5mm Arial. A project starts with 2.5mm, 3.5mm and 5mm. `rename` \
         renames it, its notes following; `delete` takes it away while no note is of it. Without `name`, it lists every type, \
         the fonts this system has, and the font that letters each type here (`drawn_with`). Under a built-in technical standard its \
         text types are read-only: `custom_standard` makes a copy",
        text_type,
    ),
    edit(
        "dimension_constraint",
        ui_msg!("Dimension Constraints"),
        &[],
        "{id, equal?: bool, locked?: [segment, …]} an aligned or linear dimension's constraints, as Revit's EQ and padlocks: \
         `equal` keeps its segments equal (what it measures to between its first and last moves to keep them so, its ends \
         staying); `locked` lists the segments (counted from 0, west to east or south to north) kept at the lengths they \
         have now. After any command, what a constrained dimension measures to moves with what the command moved, or the \
         command is refused, saying which dimension can't be kept",
        dimension_constraint,
    ),
    edit(
        "dimension_segment",
        ui_msg!("Delete Dimension Segment"),
        &[],
        "{id, segment} takes one segment out of an aligned or a linear dimension's chain: the chains either side of it stay, \
         each measured to the references it had, so the deleted segment's measures are not made one with a neighbour; the left \
         chain keeps this dimension, the right one is new at the same line. A chain left with one segment loses its equality, \
         and a chain's only segment takes the dimension away. Locks and segment texts follow the references that remain. \
         Returns {id, deleted, values, right?, right_values?}, or {deleted: id}",
        dimension_segment,
    ),
    edit(
        "dimension_text",
        ui_msg!("Dimension Text"),
        &[],
        "{id, segment?, prefix?, suffix?, above?, below?, replace?} a dimension's text, as Revit's Dimension Text: what goes \
         before and after its numbers, over and under them, or in place of them. With `segment` (its numbers counted from 0, \
         west to east or south to north, as `labels` lists them), that one's own, over the dimension's where it says \
         something; an empty text clears it, and a segment with none left goes back to the dimension's",
        dimension_text,
    ),
    edit(
        "dimension_type",
        ui_msg!("Dimension Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} a dimension type of the project's, as Revit's type parameters, \
         lengths mm on paper. Graphics: `string` continuous|baseline|ordinate (Dimension String Type; baseline lines \
         `baseline_spacing` apart, 7), `tick` diagonal|arrow|open_arrow|dot|none, `tick_size` (2), `line_pen` and `tick_pen` \
         (0 to 16; 4 and 7), `color` (\"#rrggbb\" or [r, g, b]), `line_extension` past the outer witness lines (0.8), `witness` \
         gap_to_element|fixed (Witness Line Control), `witness_length` when fixed (5), `witness_gap` off what it measures \
         (0.6), `witness_extension` past the dimension line (0.8), `centre_mark` on radial and diameter ones. Text: `font` (as \
         text types take; Arial), `text_size` (2.5), `bold`, `italic`, `underline`, `width_factor` (1), `text_offset` off \
         the line (1), `background` opaque|transparent, `read` up_then_left|up_then_right (Read Convention), `units` (mm, cm, \
         m, in, ft, ft-in; null for the project's) and `decimals` (0 to 6; null as the units show), `radius_symbol` (R), \
         `diameter_symbol` (Ø), `equality_text` (EQ). A new one starts as `like` says, else as the default. A project starts \
         with `Diagonal - 2.5mm Arial` (aligned, linear, angular and arc length dimensions start in it) and `Arrow - 2.5mm \
         Arial` (radial and diameter ones). `rename` renames it, its dimensions following; `delete` takes it away while no \
         dimension is of it. Without `name`, it lists every type",
        dimension_type,
    ),
    edit(
        "grid_type",
        ui_msg!("Grid Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} a grid type of the project's, as Revit's type parameters: `symbol` \
         bubble|annotation_family|none and `heading` {family?, type?, offset?, params?, bindings?}; Graphics: `line_pattern` (a \
         line pattern of the project's, mm on paper; null, a solid line), `line_pen` (0 to 16; 4), `color` \
         (\"#rrggbb\" or [r, g, b]; #3c6496). Text: `font` (as text types take; Arial), `text_size` (2.5 mm), `bold`, \
         `italic`, `underline`, `width_factor` (1). A new one starts as `like` says, else as the default. A project starts with \
         `Grid - ISO 128` (a new grid's type), `Grid - DIN 1356`, `Grid - ASME Y14.2`, `Grid - Architectural`, `Grid - \
         Continuous` and `Grid - Compact`, each on its own line pattern. `rename` renames it, its grids following; `delete` \
         takes it away while no grid is of it. Without `name`, it lists every type and the project's line patterns",
        grid_type,
    ),
    edit(
        "spot",
        ui_msg!("Spot Elevation"),
        &["EL"],
        "{at: [x, y], view?, host?, origin?: base|survey, type?} a spot elevation: in a level's plan (the lowest by default), the \
         height of the top of what stands on the level at `at` (or of `host`), following it; in a section or an elevation, \
         of its point `at`, along and up. It reads from `origin`: the Project Base Point (the default) or the Survey Point, \
         the shared elevation, and is lettered in its type `type` (`spot_elevation_type`; the default without one); the reply \
         gives `text`, its label. In a plan, `ceiling: true` puts it in the plan's reflected ceiling plan instead of its floor \
         plan",
        spot,
    ),
    edit(
        "spot_coordinate",
        ui_msg!("Spot Coordinate"),
        &["PC"],
        "{at: [x, y], view?, ceiling?, type?, origin?: base|survey|internal, host?, end?: [x, y], leader?, shoulder?} a spot \
         coordinate in a level's plan (the lowest by default): the north and east of `at`, and its elevation, as its type \
         (`spot_coordinate_type`) says. Without `type`, the project's type that reads from `origin`: the Survey Point (the \
         shared coordinates of the active location, in metres) by default; `base`, the Project Base Point; `internal`. Its elevation is of the top of `host` (else of \
         what stands at `at`, else of the level). Its leader runs from `at` to `end` (else up and to the right, 8 mm on \
         paper), its text on a shoulder there; `leader: false` puts the text beside the point, `shoulder: false` leaves the \
         shoulder out. `modify` changes `type`, `end`, `leader` and `shoulder`. `ceiling: true` puts it in the plan's reflected \
         ceiling plan. The reply gives `north`, `east` (mm) and `text`, its lines",
        spot_coordinate,
    ),
    edit(
        "north_arrow",
        ui_msg!("North Arrow"),
        &[],
        "{at: [x, y], view?} place an arrow pointing to true north in a plan (the lowest by default). Its direction \
         follows the active project location and its size stays fixed on paper",
        north_arrow,
    ),
    edit(
        "spot_coordinate_type",
        ui_msg!("Spot Coordinate Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} a spot coordinate type of the project's, as Revit's type \
         parameters, lengths mm on paper. Constraints: `rotate_with_component` (its text turns with the component it reads). \
         Graphics: `leader_arrowhead` filled|empty|dot|empty_dot|none, `arrowhead_size` (2.5), `leader_pen` and \
         `arrowhead_pen` (0 to 16; 1), `leader_color` (\"#rrggbb\" or [r, g, b]), `symbol` none|cross|target, \
         `symbol_size` (3). Text: `font` (Arial), `text_size` (2.5), `bold`, `italic`, `underline`, `width_factor` (1), \
         `text_color`, `text_offset_leader` (1), `text_offset_symbol` (1), `text_location` above_leader|below_leader, \
         `background` opaque|transparent, `origin` base|survey|internal (Coordinate Origin), `top` and `bottom` \
         north_south|east_west|none (Top Value, Bottom Value), `north_south_indicator` (\"N \"), `east_west_indicator` \
         (\"E \"), `include_elevation`, `elevation_indicator` (\"EL \"), `indicator` prefix|suffix, `units` (mm, cm, m, in, \
         ft, ft-in; null for the project's) and `decimals` (0 to 6), `alternate` none|right|below with \
         `alternate_units`, `alternate_decimals`, `alternate_prefix` and `alternate_suffix`. A new one starts as `like` \
         says, else as the default. A project starts with `Spot Coordinate - Project Base Point` and `Spot Coordinate - \
         Survey Point`. `rename` renames it, its spot coordinates following; `delete` takes it away while none is of it. \
         Without `name`, it lists every type",
        spot_coordinate_type,
    ),
    edit(
        "spot_elevation_type",
        ui_msg!("Spot Elevation Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} a spot elevation type of the project's: `units` (mm, cm, m, in, ft, \
         ft-in; null for the project's), `decimals` (0 to 6; null for the project's precision; not in inches or feet and \
         inches), `symbol` none|triangle|rectangle|annotation_family (rectangle puts the label in a rectangular frame, as \
         Ukrainian drawings mark a level; annotation_family uses `heading.family`), `symbol_size` (5), `heading` \
         {family?, type?, offset?, params?, bindings?, text_offset?, \
         label?}, and its text's `font` (BIMCraft Lettering), `text_size` (2.0), `bold`, `italic`, `underline`, \
         `width_factor` (1) and `text_color`. A new one starts as `like` says, else as the default. A \
         project starts with `Spot Elevation`. `rename` renames it, its spot elevations following; `delete` takes it away \
         while none is of it. Without `name`, it lists every type and the system's fonts. Under a built-in technical standard \
         its spot elevation types are read-only: `custom_standard` makes a copy",
        spot_elevation_type,
    ),
    edit(
        "level_type",
        ui_msg!("Level Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} a level type of the project's: `units` (mm, cm, m, in, ft, ft-in; \
         null for the project's), `decimals` (0 to 6; null for the project's precision; not in inches or feet and inches), \
         `show_name` (true), `symbol` none|triangle|circle|annotation_family, `symbol_size` (5), `heading` {family?, type?, offset?, \
         params?, bindings?, text_offset?, label?}, and its text's `font` (BIMCraft Lettering), `text_size` (2.0), \
         `bold`, `italic`, `underline`, `width_factor` (1) and `text_color`. A new one starts as `like` says, else as \
         the default. A project starts with `Level Head`. `rename` renames it, its levels following; `delete` takes it away \
         while no level is of it. Without `name`, it lists every type and the system's fonts. Under a built-in technical \
         standard its level types are read-only: `custom_standard` makes a copy",
        level_type,
    ),
    edit(
        "section_type",
        ui_msg!("Section Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} a section type of the project's: `start_marker` \
         flag|tick|annotation_family|none, `end_marker` flag|tick|annotation_family|none, `start_family` and \
         `end_family` {family, type?, offset?, params?, bindings?} when that end is annotation_family, `heading` \
         {family?, type?, offset?, params?, bindings?, text_offset?, label?}, `numbering` {mode manual|auto, style \
         arabic|cyrillic_upper, next?, prefix?, suffix?, separator?, exclude?}, and \
         its text's `font` (BIMCraft Lettering), `text_size`, `bold`, `italic`, `underline`, `width_factor` and \
         `text_color`. A new one starts as `like` says, else as the default. A project starts with `Section Head`. \
         `rename` renames it, its sections following; `delete` takes it away while none is of it. Without `name`, it \
         lists every type and the system's fonts. Under a built-in technical standard its section types are read-only: \
         `custom_standard` makes a copy",
        section_type,
    ),
    edit(
        "elevation_type",
        ui_msg!("Elevation Types"),
        &[],
        "{name?, like?, rename?, delete?: true, …values} an elevation type of the project's: `marker` \
         circle_flag|arrow|annotation_family|none, `heading` {family?, type?, offset?, params?, bindings?, text_offset?, \
         label?}, `numbering` {mode manual|auto, \
         style arabic|cyrillic_upper, next?, prefix?, suffix?, separator?, exclude?}, and its text's `font` (BIMCraft \
         Lettering), `text_size`, `bold`, `italic`, `underline`, `width_factor` and `text_color`. A new one starts as \
         `like` says, else as the default. A project starts with `Elevation Head`. `rename` renames it, its elevations \
         following; `delete` takes it away while none is of it. Without `name`, it lists every type and the system's fonts. Under a built-in technical standard its elevation types are read-only: \
         `custom_standard` makes a copy",
        elevation_type,
    ),
    edit(
        "spot_slope",
        ui_msg!("Spot Slope"),
        &[],
        "{at: [x, y], view?, ceiling?, host?} a spot slope in a level's plan (the lowest by default; `ceiling: true`, its \
         reflected ceiling plan): how steeply the top of the floor \
         or roof at `at` (or `host`) falls there, %, an arrow pointing downhill; it follows the top. The reply gives `slope` \
         and `toward`, the way down in plan (null on the level)",
        spot_slope,
    ),
    edit(
        "tag",
        ui_msg!("Tag by Category"),
        &["TG"],
        "{ids?: [id,…], label?, level?, ceiling?, category?, offset?: [dx, dy], leader?} tags elements with a field of theirs: a door's or \
         window's mark, a room's name, else the type, or `label`, any field its category's schedule has (`Height`, `Area`, a \
         project parameter); doors, windows, walls, columns, components, floors, ceilings, roofs, rooms, runs and stairs. `offset` \
         mm from the point it names (beside the wall for a door or window, else up and right); without ids, every door and window \
         on the level not tagged yet, or of `category`. `level` is the plan it is in: a level's, a plan view or a detail of a \
         plan; `ceiling: true`, that plan's reflected ceiling plan rather than its floor plan",
        tag,
    ),
    edit(
        "section",
        ui_msg!("Section"),
        &["CR"],
        "{start: [x,y], end: [x,y], near?, depth?, name?, type?, number?} a section view along the line, looking to its left \
         (drawn west to east, it looks north): it cuts the model at the line and sees from `near` mm past it (0, its line, \
         without one) to `depth` mm past it, or everything without a far clip. `type` names a section type; at an automatic \
         type a new section takes the next `number`",
        section,
    ),
    edit(
        "elevation",
        ui_msg!("Elevation"),
        &[],
        "{on?: id, reference?: [[x,y],[x,y]], facing?: north|south|east|west, at?: [x,y], start?, end?, near?, depth?, name?, \
         type?, number?} an elevation view. It sees from `near` mm past its line (0, its line, without one) to `depth` mm \
         past it, or everything without a far clip. With `on` (a wall, a line, a floor's, roof's or ceiling's edge, a grid or any element with a straight \
         edge, the project's or a link's by the id its view gives it) and `at`, it looks square at that element's straight edge \
         nearest `at` (a wall's centre line) from `at`'s side of it: its mark stands at `at`, or 1.5 m out from the edge when \
         `at` is on it (within a metre). `reference` gives the line itself instead of `on`. That line is kept in the \
         elevation as `reference`, a line of its own and no tie to the element: moved to the line's other side the elevation \
         turns round to look at it still, and `modify` with `reference` null lets it go. Without those, of the building's \
         side `facing` (North shows the north side, looking south), from 3 m out, or through `at`; with `at` alone, of the \
         side it's on; with `start` and `end`, along that line, looking to its left; with none, the four not there yet",
        elevation,
    ),
    edit(
        "sheet",
        ui_msg!("Sheet"),
        &[],
        "{number?, name?, size?: ISO A0–A4|ISO B1–B4|ARCH A–E|ARCH E1–E3|ANSI A–E|SUPER B|width x height in mm, \
         orientation?: landscape|portrait, title_block?, fields?: {KEY: text}} a sheet of paper (A3 landscape by default), \
         with a title block: the built-in one, or the project's `title_block` of that name (see `title_block`), its sheet \
         fields filled in from `fields`, or with `title_block` \"none\" (or false) none at all: no border, title box or \
         folding marks, for one drawn on the sheet itself; named sizes landscape, custom ones as given, 100 to 1219.2 mm a \
         side and, with a title block, wide enough for the standard's title block and margins (210 mm, 211.75 under ANSI); \
         `portrait` swaps the paper's width and height and keeps the views where they are; numbers run A101, A102…. \
         `modify` changes them later: `orientation` (landscape or portrait), `title_block` (\"\" or true for the built-in, \
         \"none\" or false for none), `fields` (a key's value null to clear it)",
        new_sheet,
    ),
    edit_files(
        "title_block",
        ui_msg!("Title Blocks"),
        &[],
        "{name?, like?, starter?, rename?, delete?: true, path?, units?: auto|mm|cm|m|in|ft, width?, height?, font?, drawing_area?, template_border?, sizes?, \
         lines?, fills?, texts?, fields?} a title block of the project's own, as Revit's title block families with labels, which a sheet names to be \
         drawn with it in its bottom right corner, inside the border, in place of the built-in title box. Without `name`, the \
         project's title blocks, its title fields' values and the automatic fields. drawing_area [[left,bottom],[right,top]] is in sheet mm for automatic placement; template_border:true omits the standard frame and keeps fold marks. Other lengths are mm on paper from the title \
         block's bottom left corner: `width` and `height` its box; `font` what letters its texts (Arial unless told; any the system has); `lines` [{points: [[x, y], …], closed?, pen?: 0 to 16 (1)}]; \
         `fills` [{rings: [[[x, y], …], …]}], filled through (a logo); `texts` [{at: [x, y] on the baseline, text, size?: \
         capitals mm (2.5), angle?: degrees, align?: left|center|right, width_factor?: 0.1 to 10 (1), color?: [r, g, b], \
         wrap?: [width, height] mm, which wraps its words and shrinks it until it fits that box}]. A text may name fields as `{KEY}`: the automatic ones \
         (PROJECT, SHEET_NAME, SHEET_NUMBER, SCALE, DATE, SHEET_INDEX, SHEET_COUNT, REVISION) or the title block's `fields` \
         [{key, label?, scope?: sheet|project, default?}]: a project field has one value for every sheet (`title_values`), a \
         sheet field each sheet's own (`sheet`'s and `modify`'s `fields`). `path` reads a DXF (or a DWG, which the desktop and the \
         command line read as DXF) drawn at full size on paper, in `units` (auto: the file's own, else mm): its lines, arcs, \
         circles and polylines as lines, its solid hatches as fills, its texts as texts, moved to its extents' corner, which \
         become its box; each key its texts name becomes a sheet field, or keeps the field it was. A new one starts as the \
         built-in title box drawn as one (`like` another, or a `starter`: a ready-made one with the project's information in it, which the \
         listing names: ISO 7200, ASME Y14.1 and NBR 16752 each for small papers and large ones, original layouts with their labels in the \
         project's language), and what's given goes over it. `sizes` [\"A3\", \"ANSI D\", …] are the papers it is for: a sheet that names no \
         title block is drawn with the first of the project's, by name, that lists its paper, else the built-in one; a sheet's `elements` \
         say it as `title_block_by_size`. A starter lists its papers, so loading one changes how the sheets of those papers are drawn \
         (`sizes: []` leaves it for sheets that name it). `logos` [{path | image, at: [x, y], width?, height?}] places pictures in it, under its \
         lines and lettering: a `path` is a PNG or a JPEG file (kept in the project once, as a texture's picture is; a transparent PNG \
         is over white), an `image` a picture of the project's; `at` is its bottom left corner and `width` or `height` its size in mm \
         from the title block's bottom left corner (one alone keeps its proportions; up to 250 mm a side, 8 to a title block); the \
         list replaces the block's, `[]` or null takes them all away",
        title_block,
        // The DXF or DWG `path` names, when it names one.
        Files::Conditional,
    ),
    edit(
        "title_values",
        ui_msg!("Title Block Values"),
        &[],
        "{values?: {KEY: text or null}} the project's values of its title blocks' project fields (and of an automatic field, \
         DATE say, to give every sheet that instead): a key's null clears it. A key of the project's information (CLIENT, \
         PROJECT_NUMBER, PROJECT_ADDRESS, PROJECT_STATUS, ISSUE_DATE, AUTHOR, ORGANIZATION, ORGANIZATION_DESCRIPTION, BUILDING) \
         sets that field of it, as `project_info` does. Without `values`, what they are, the information's among them",
        title_values,
    ),
    edit(
        "place",
        ui_msg!("Place View"),
        &[],
        "{sheet: number or id, view: a level's, section's, elevation's, schedule's or 3D view's name or id, at?: [x, y], \
         scale?, angle?, azimuth?, elevation?, detail_number?: positive integer} puts the view on the sheet at 1 : `scale` (by \
         default the view's own, see `scale`; an \
         unscaled 3D view uses the finest offered project scale from the default up that fits the sheet's room, or the coarsest \
         if none fits; a schedule keeps its size), its middle `at` mm from the paper's bottom left corner (by default in a free \
         spot clear of the other views, their titles and the title block, or in the title block's drawing area; right of all \
         views when full); `angle` turns it counter-clockwise about its middle, degrees, 0 by default, and the free spot and \
         the paper test use its turned bounds; a view goes on one sheet. `detail_number` is only for a section and is unique \
         on the sheet; `modify` can renumber it or clear it with null. Returns {id, at, scale, angle}, and a `warning` when \
         the view or its title reaches past the paper. Told a scale of its own, the viewport keeps it whatever the view's later \
         changes, until `modify {follow_scale: true}`, which gives it the view's scale again, whatever `scale` comes with it. A \
         schedule (Room Schedule, Door Schedule…) or the 3D view ({3D}, seen from `azimuth` and `elevation` degrees) comes to be \
         as it's first placed",
        place,
    ),
    edit(
        "detail_view",
        ui_msg!("Callout"),
        &[],
        "{parent: a plan's, section's or elevation's name or id, region: [[x, y], [x, y]], scale?: 1–50, name?, number?} a \
         callout: a fragment of its parent drawn larger, at 1 : `scale` (5 by default), cropped to `region` (in the \
         parent's coordinates: its south-west and north-east corners in a plan, its distance along the line and its heights in \
         a section or an elevation), with a callout on the parent that opens it. Its annotation (lines, regions, text, \
         dimensions) is in the parent's coordinates, so it follows the model and stays put when `modify` moves the region. \
         `number` is its mark on the callout (`У-03`; made in order when not given), and its name follows it",
        detail_view,
    ),
    edit(
        "crop",
        ui_msg!("Crop View"),
        &[],
        "{view, region?: [[x, y], [x, y]] | null} crops a level's plan to the region's south-west and north-east corners \
         (plan mm), or a section or an elevation to its bottom left and top right (along its line from its start, and up: \
         its line then runs between them, and the notes in it stay put); null uncrops it; without a region, it crops to \
         what the view shows now",
        crop,
    ),
    edit(
        "duplicate_view",
        ui_msg!("Duplicate View"),
        &["DP"],
        "{view, mode?: duplicate|detailing|dependent, name?} duplicates a plan (a level's own plan, or a plan view), a section \
         or an elevation. A section or an elevation accepts only `duplicate`: a new independent one with the same cut line or \
         direction, reference, mark, depth, crop, graphics, assigned template, scale and underlay, without annotation. \
         Schedules, sheets and the 3D view aren't duplicated yet. For plans, `duplicate` (the default) has \
         the same view range, crop and graphics and no annotation of its own; `detailing` copies the dimensions, tags, notes \
         and spot elevations in it too, as its own; `dependent` follows its parent's view range, graphics, scale and detail \
         (change those in the parent), has a crop of its own and shows its parent's annotation as well as its own. Named \
         `name`, else `<view> Copy 1` (`<view> Dependent 1`). Commands that take a level or a view take it by name or id, \
         and what is drawn, dimensioned, tagged or noted there is in it",
        duplicate_view,
    ),
    edit(
        "underlay",
        ui_msg!("Underlay"),
        &[],
        "{view, source?: view | null, on?, color?: \"#rrggbb\" | [r, g, b], fills?, hide_annotation?, front?, offset?: [x, y], \
         move?: [dx, dy], angle?, rotate?: degrees, about?: [x, y], reset?} another view drawn under plan, section or elevation \
         `view`, as Archicad's Trace & Reference: any plan (a level's or a plan view), section or elevation but itself, as its own \
         view range, graphics and crop draw it, in one colour (`color`, orange until given another), never picked, only snapped \
         to. `source` picks it (by name or id) and turns it on; null takes the underlay off the view; `on` false hides it and \
         keeps its settings. `fills` (true) draws its fills and patterns in a light wash of its colour; `hide_annotation` (true) \
         leaves out its dimensions, tags, notes, grids, levels and other annotation; `front` draws it over the view instead of \
         under it. It is fitted by the internal origin (in a section, where it falls along the line, at height 0); `offset` \
         (mm, in the view's own axes: a plan's east and north, a section's along and up) and `angle` (degrees \
         counter-clockwise) set where it is, `move` moves it by as much again, `rotate` turns it by that many degrees about \
         `about` (the internal origin's place without one), and `reset` puts it back on the internal origin. The underlay is \
         the view's, saved with it, and a duplicate of the view has it too. It is not Revit's Underlay (a plan's range of \
         levels), and a working aid: it is not printed, exported or put on sheets. Without any of these it only says what the \
         view has",
        underlay_cmd,
    ),
    edit(
        "scale",
        ui_msg!("View Scale"),
        &[],
        "{view, scale?: 1 | … | 100000} a plan's, section's or elevation's scale, 1 : `scale`: the paper the view stands for, \
         1 mm of paper being `scale` mm of the model. Its annotation (lettering, grid bubbles, tags, dimension ticks…) and its \
         line weights (pens) are that paper's, so a screen shows them as the paper would at its zoom. Every view has one: \
         1 : 100 until it is given another, and null is refused. A view placed on a sheet takes it for the viewport's scale, and \
         the viewports of it there follow when it changes, unless one was placed at a scale of its own. Without `scale` it \
         only says what the view has",
        view_scale,
    ),
    edit(
        "detail",
        ui_msg!("Detail Level"),
        &[],
        "{view, detail?: coarse | medium | fine} how much a plan, a section or an elevation draws of what it cuts: coarse, one \
         poché and openings as their gaps; medium, compound layers with the lines between them and an opening's leaf, swing and \
         glass; fine (the default), the layers' patterns and a floor's surface pattern too. A family's forms and symbols with \
         Visibility Settings (`family` `visibility`) are drawn only at the levels they tick, in every view. A 3D view (`{3D}` \
         for the default one, made when its level first changes) has a detail level too, which only those settings read. \
         Without `detail` it only says what the view has",
        view_detail,
    ),
    edit(
        "stair_storeys",
        ui_msg!("Separate Storeys"),
        &[],
        "{id} makes multistorey stair `id` a stair for each storey it climbs, each on its own level up to the next, so any one \
         of them can be changed apart from the others. The first stays stair `id`; the answer lists the others. The stairs are \
         as they were, storey by storey",
        stair_storeys,
    ),
    edit(
        "stair_display",
        ui_msg!("Stair Display"),
        &[],
        "{view, below?, same?, above?, by_type?: true} how stairs show in a plan view, in place of what each stair's type says: \
         `below`, `same` and `above` for the level under a stair, its own level and the level it climbs to, each \
         break_visible_hidden, no_break_visible, below_visible, above_visible, no_break_hidden, above_hidden, below_hidden, \
         break_all_visible, break_hidden_visible or not_shown; one not given stays as the view has it (as the usual type has it, the \
         first time). `by_type`: true goes back to each type's own. Without any it only says what the view has",
        stair_display,
    ),
    edit(
        "visual_style",
        ui_msg!("Visual Style"),
        &[],
        "{view?: \"{3D}\" | a 3D view's name or id, style?: shaded | hidden_line | wireframe} how a 3D view draws its surfaces: \
         shaded (lit, in their materials' colours and textures, the default); hidden_line (paper-white with their edges, what \
         a face hides staying hidden); wireframe (every edge, seen through the faces). Without `style` it only says what the \
         view has; the default 3D view comes to be as it is first changed",
        visual_style,
    ),
    edit(
        "type",
        ui_msg!("Edit Type"),
        &[],
        "{category: wall|floor|ceiling|door|window|column|structuralcolumn|footing|roof|railing|room|toposolid|framing|beam|stripfooting|pipe|duct|conduit|\
         cabletray|wire|downconductor|groundconductor|cable|curtainpanel|mullion|cornermullion, name, thickness? | width?, height?, sill?, operation? | width?, depth?, round?, \
         material?, profile?, shape?, web?, flange?, radius?, clear_section? | height?, spacing?, rails?, posts?, panel?, transition?, extra?, extension?, plan?, line_visible?, line_hidden? | floor?, floor_offset?, ceiling?, ceiling_offset?, colour?\
         | spacing?, layout?, thickness?, depth?, material?, bottom_plates?, top_plates?, kings?, jacks?, window_rough?, door_rough?, headers?, \
         sill_plates?, corner?, tee?, blocking?, stock?, rim?, lap?, bridging?, trimmers?, under_partitions?, ridge?} creates the type, or \
         changes it everywhere it's used. \
         A wall type's `framing` (a framing type's name, null for none) frames every wall of it: one of its structure layers \
         must be marked `framed` (its layers' `framed: true`, one at most), and that layer is kept as thick as the framing \
         type's `depth`. A framing type (see `frame`; all mm, every field optional, a new one starting from 2x4 at 16\" for a bearing wall) has \
         `spacing` (406.4; the grid's stud centres apart), `layout` (start | end | centre: where the grid is measured from along \
         the framed length), `thickness` (38: a stud's and a plate's), `depth` (89: how deep a stud is across the wall; a \
         wall type framed with it has its framed layer kept this thick), `material` (null: the structure layer's), `bottom_plates` (1), `top_plates` (2), `kings` and `jacks` (1 each \
         side of an opening), `window_rough` [25, 13] and `door_rough` [50, 41] (what the rough opening adds to the opening's \
         width and on top of its height), `headers` ([{up_to: 1250, depth: 184, plies: 2}, {depth: 235, plies: 2}]: the first \
         whose `up_to` holds the rough opening's width is used, `plies` side by side on edge, or `flat: true` laid flat as wide \
         as the layer: a partition's [{depth: 38, flat: true}]), `sill_plates` (1), `corner` (three_stud | two_stud | none), \
         `tee` (studs | none), `blocking` (heights over the wall's base of rows of flat blocking, []) and `stock` (the lengths a \
         cut list picks from, shortest first); for a floor (its joists `spacing` apart, `thickness` thick and as deep as its \
         type's structure layer), `rim` (true: a rim joist along each edge the joists end on), `lap` (0: joist pieces butt on \
         the centre line of a beam or wall they're cut over; more, each runs that far past it, at most halfway to the next, \
         and every other piece lies a thickness over, side by side), `bridging` (0: none; else the longest a joist runs between rows of solid blocking, 300 \
         or more), `trimmers` (2, 1 to 3: plies of trimmer each side of an opening and of header across each end) and \
         `under_partitions` (true: a pair of joists under each wall standing on the floor along its joists); for a roof (its \
         rafters `spacing` apart up each slope, `thickness` thick and as deep square to the slope as its type's structure \
         layer), `rim` (a sub-fascia along each eave), `lap` (where a rafter longer than the longest `stock` is spliced over \
         walls or beams, into the fewest pieces that stock holds and of those the split whose longest piece is shortest), \
         `bridging` and `trimmers` as a floor's, and `ridge` (true: a ridge board where two slopes meet at a \
         ridge, the rafters stopping at its faces). Fields given replace the type's; others are kept. \
         A room type may name a `floor` type and a `ceiling` type (null, none; a new project's Standard has neither): each of its \
         rooms then has a floor (its top `floor_offset` mm over the room's level, 0) and a ceiling (its underside \
         `ceiling_offset` mm over it, 2600) of its own, made when the room is bounded and kept along its boundary at the walls' \
         faces after every command, wherever the project measures rooms (`room_area`); a room not enclosed keeps the ones it has \
         as they are until it is enclosed again, and a frozen room's stay as it was frozen. At the centre lines that is a second \
         boundary found for each level a command changes. See `room_finish`. A room type's `colour` ([red, green, blue], or null \
         for none) fills its rooms on plans and styles their spaces in IFC. A curtain panel's type is a `thickness`, a \
         `material` and an `offset` from the grid's plane toward the exterior. A mullion's is a `width` along the wall's face, a `depth` \
         across it, a `material`, and `offset_x` along the face and `offset_y` toward the exterior, both from its centre. A corner mullion's \
         is the same with `rotation`, degrees from the wall that holds it toward the other, `auto_rotation` to add half the corner's turn to it, \
         which keeps a rotation of 0 square to the corner's diagonal at any angle, and its offsets from the two walls' grid planes. A column's, a structural column's or \
         a footing's type is a `width` by `depth`, or `round` (`width` across); a run's (a beam's, a pipe's, a cable tray's…) too, \
         made of a `material` of the library. Set `clear_section` to {diameter} for a round conduit or {width, depth, enclosure?:blind_box|lidded_box} \
         for a rectangular cable tray (mm), or null to clear it. Steel beam/structural-column types accept `profile` (IPE 80-600, HEA/HEB 100-600, \
         e.g. IPE 300) or `shape` I/H, U, L, T, RHS/SHS or CHS plus `width`, `depth` and plates. I/U/T take `web`, `flange`, \
         `radius`; L takes `thickness`, `radius`; RHS/CHS take `thickness` (CHS width is its diameter); `turned: true` turns \
         a section half round in its plane (a T's flange below, an inverted T). `shape: rectangle` \
         removes the profile. Beam/structural-column creation auto-adds a catalogue type when its given name is absent. \
         Catalogue beams default to Metal. Schedules expose Profile, Section Area (cm²), Weight per Metre (kg/m), Weight (kg; \
         assumes steel at 7850 kg/m³). A wall type may have `layers` [{function?: structure|\
         substrate|thermal|membrane|finish, material?, thickness}, …] from its exterior side in: it's as thick as they are, \
         its core from its first structure layer to its last, and a new `thickness` goes to its structure. A ceiling type may \
         have `grid`: its square tiles' width, mm, which reflected ceiling plans draw (0, none); a railing type, `height` (its \
         rail over what it runs along) and `spacing` (its balusters' centres, 0 for none). Floor, roof, ceiling and toposolid \
         types may have `layers` too, from the top down; a layer's `material` is one of the library's (see `material`). A \
         toposolid type's `thickness` is how thick its toposolids are (Revit's Default Thickness)",
        edit_type,
    ),
    edit_files(
        "material",
        ui_msg!("Materials"),
        &[],
        "{name, color?: \"#rrggbb\" | [r, g, b], transparency?: 0-100, cut?, cut_color?, cut_background?, cut_background_color?, surface?, \
         surface_color?, surface_background?, surface_background_color?, texture?: {kind?, size?: [w, h], angle?, offset?: [x, y], path?, \
         image?} | null, cut_image?: {size?, angle?, offset?, path?, image?} | null, surface_image?: (the same) | null, \
         parameters?: {name: value | null}, rename?, duplicate?: new name, delete?: true} a material of the project's \
         library, created or changed: its colour in shaded 3D \
         views, its `transparency` there (percent of what lies behind it that shows through, 0 opaque; the starter Glass has 70), \
         the pattern its cut shows in plans and sections (where a layer is wide enough to hold it), and the one its \
         surfaces show at its size in the building (a floor's top in plan, a ceiling's underside in its ceiling plan). Patterns: \
         none, solid, diagonal, crosshatch, horizontal, vertical, grid, brick, concrete, insulation, or the name of one of the \
         project's fill patterns (see `fill_pattern`), kept while the material shows it and renamed with it. Its `texture` is what its \
         surfaces look like in the 3D view, over its colour, a tile of it `size` mm across and up, turned `angle` degrees and \
         moved `offset` mm: a pattern drawn in code, `kind` brick, block, boards, concrete, plaster, tile, roof, fabric, metal \
         or insulation (at its natural size unless `size` says); or `image`, a picture: the PNG or JPEG file at `path`, taken \
         into the project (up to 1024 px a side, 24 pictures), or one the project holds (`image`, its id from `inspect`); null \
         takes the texture away. `cut` and `surface` are the foreground patterns, drawn in `cut_color` and `surface_color` (null, the \
         drawing's ink); `cut_background` and `surface_background` are the patterns behind them, of the same names (`none` or null \
         for none), in `cut_background_color` and `surface_background_color`. `cut_image` and `surface_image` are image fills: a \
         picture its cut or its surfaces show in place of both their patterns, a tile of it `size` mm across and up (a metre across \
         by default), turned `angle` degrees and moved `offset` mm, as a texture's: the PNG or JPEG file at `path` (up to 8 MB, kept \
         at up to 512 px a side) or one of the project's (`image`); null takes it away. `parameters` sets its values, null or \"\" taking one \
         away: the built-in Mark, Description, Class, Keywords, Comments, Manufacturer, Model, URL (text) and Cost (a number, 0 or more), \
         and project parameters for the `material` category (see `parameter`). `duplicate` copies it under a new name. `rename` \
         renames it, the layers using it following; `delete` takes it away, while no layer uses it. `inspect` lists the library and \
         the pictures",
        material,
        Files::Conditional,
    )
    .menu("Manage > Materials"),
    edit_files(
        "standard_color",
        ui_msg!("Standard Colors"),
        &[],
        "{action?: list|create|import|remove, collection?, search?, code?, name?, file?, source?, replace?, path?} collections of named \
         colours, as near as a screen comes: `RAL` (RAL Classic, the default) and `CSS` ship with BIMCraft, and each says its `source`. \
         `list` (the default) gives a collection's colours, those whose code or name holds every word of `search`, and the \
         `collections` there are. `create` (the default given a `code`) makes a material of colour `code`, solid on its surfaces and \
         where it is cut, named `RAL 3020 Traffic red` or `name`; one of that name already there is left as it is (`created` false). \
         `import` keeps the CSV `file` as the user's own collection named `collection`, for every project, never inside one: a row \
         is `code, name, #rrggbb` or `code, name, r, g, b`, with `source` saying where it is from and `replace` to replace one of that \
         name; `remove` takes one of the user's away. `path` is the file they are kept in; by default beside the user's favorites",
        crate::standard_colors::command,
        Files::Conditional,
    )
    .menu("Manage > Materials"),
    edit_files(
        "favorite",
        ui_msg!("Favorites"),
        &[],
        "{action?: list|save|load|delete, kind?: material|family|title_block, name?, as?, replace?, path?} the user's favorites, \
         kept in a file of their own (`path`; by default in their configuration folder) for every project to use: `save` the \
         project's material, family or title block `name` (a material with the picture its texture is made of, a family with \
         the materials it is made of, a title block with the pictures of its logos), under another name with `as`; `load` a favorite into the project, under another name with `as`, or over \
         one it has already with `replace`; `delete` one from the favorites; `list` them (the default)",
        favorite,
        Files::Conditional,
    )
    .menu("Manage > Favorites"),
    edit_files(
        "shared_parameters",
        ui_msg!("Shared Parameters"),
        &[],
        "{path, action?: list|create|add_group|add|load|export, group?, name?, guid?, kind?: length|number|integer|angle|area|\
         volume|yesno|material|text|url|familytype, of?: category, description?, visible?, modifiable?, family?, instance?, \
         under?: constraints|construction|dimensions|graphics|identity-data|materials-and-finishes|text|visibility|electrical|\
         mechanical|plumbing|structural|data|other, replace?} a shared parameters file, as Revit's Manage > Shared Parameters \
         keeps one: a plain-text file of the user's own at `path` (given on every call; it is never part of the project), in \
         Revit's tab-separated layout (versions 2 and 1 read, 2 written), listing groups and in them parameters, each a GUID, a \
         name, a data type, a description, whether it is `visible` and whether the user may change it (`modifiable`). `list` \
         (the default) reads it: its `version`, its groups (`id`, `name`) and each one's `parameters` (`guid`, `name`, `kind` — \
         null for a data type BIMCraft has no kind for, which is listed and kept but can't be loaded — `datatype` as written, `of` \
         for a family type, `description`, `visible`, `modifiable`, the `line` it is on, and the project's `families` holding \
         it). `create` writes an empty file (refused over one there unless `replace`). `add_group` adds a `group`, named. `add` \
         adds parameter `name` of `kind` to an existing `group`, with a new GUID unless `guid` is given, a family type with `of`, \
         `description` one line, `visible` and `modifiable` true unless false. `load` adds a parameter of the file, by `name` or \
         `guid`, to `family`, as Revit's Add Parameter > Shared Parameter does: its GUID becomes the parameter's `shared`, its \
         name and kind are the file's (and can't be changed in the family), `instance` and `under` (the heading it is listed \
         under; none, its kind's) are the caller's, and a family type whose category the file can't say takes `of`; refused \
         where the family has a parameter of that name, or the project shares that GUID under another name or kind, or that \
         name as another GUID. `export` writes `family`'s shared parameters (none named, every family's) into the file, \
         creating it if there is none, new ones under `group` (by default the family's name, else `Exported Parameters`): what \
         the file has by that GUID is kept as the file says it, and one the file holds as another name or kind, or a name it \
         holds as another GUID, is refused naming its line. A file that isn't one is refused naming its line, and is never \
         written over; files are capped at 4 MiB and 100,000 lines. Only `load` changes the project, one undo step",
        shared_parameters,
        Files::Write,
    )
    .menu("Manage > Shared Parameters"),
    edit(
        "paint",
        ui_msg!("Paint"),
        &["PT"],
        "{id | ids, face?, material} paints a face of the elements with a material of the library, as Revit's Paint does: its \
         colour and texture show in the 3D view over what their types are made of. `face`: a wall's `exterior` or `interior`, a \
         floor's, roof's or ceiling's `top` or `bottom`, and `all` for a column, a component, a door, a window, a stair, a ramp or \
         a railing; without it, every face the elements have. `material` null takes the paint off",
        paint,
    ),
    edit(
        "parameter",
        ui_msg!("Project Parameters"),
        &[],
        "{name, kind?: text|number|integer|length|area|volume|angle|yesno, categories?: [wall|floor|ceiling|roof|door|window|room|\
         column|component|stair|ramp|railing|railingrail|railingpost|railingbaluster|railingpanel|mass, …], sets?: {category: property set name|null}, classification?: {system, \
         edition?}|null, rename?, delete?: true, description?, group?, read_only?: bool, scope?: instance|type, dictionary?: null, \
         vary_by_group?: bool} a project parameter, as Revit's Manage > Project Parameters makes one: a value of its kind each element of its \
         categories may have of its own, set with `modify {id, params: {name: value}}`, or, `scope` type, each of their types, \
         set with `type_parameter`. Rooms, stairs, ramps and masses have no types. Made a type parameter, its elements' values \
         are wiped (answers `wiped`); made an instance parameter, each type's value is copied to its elements (`copied`). \
         (Lengths in mm, areas in m², volumes in m³, angles in degrees, yes or no as true or false.) Off a category, that \
         category's elements lose their values of it; deleted, every element does; renamed, they follow it, as schedules, their \
         formulas, filters and tags do. `sets` names the IFC property set a category's values go in (an import keeps the one \
         they came in; none: `Project Parameters`); `classification` makes a text parameter a classification system's codes, \
         which IFC holds as classification references. `group` (one of Revit's, or a name of the project's own) and \
         `read_only` are how Properties shows it. `dictionary` null makes one from a dictionary a project parameter again. \
         `vary_by_group` true is Revit's Values can vary by group instance: a grouped element's value is its own in each group, \
         set with `modify` without Edit Group; false (the default, Values are aligned per group type) makes it the group type's, \
         changed in Edit Group, and turned back to false each group's members take their type's value (answers `aligned`). \
         `parameter_list` lists them",
        parameter,
    )
    .menu("Manage > Project Parameters"),
    other(
        "parameter_list",
        ui_msg!("Parameter List"),
        "{} every project parameter with its id, GUID, whether it is shared (from a dictionary), its settings and what uses it \
         (values, schedules, view filters, tags, calculated fields); the dictionaries in use and the category mapping kept",
        crate::parameters::list,
    ),
    edit(
        "parameter_batch",
        ui_msg!("Parameter Batch"),
        &[],
        "{ops: [{op?: set, …`parameter`'s params} | {op: delete, name} | {op: duplicate, name, as?} | {op: rename, names: [..], \
         prefix?, suffix?, find?, replace?}], dry_run?: true} several changes to project parameters, all or none and one undo step. \
         A duplicate is a parameter of its own, with its own GUID; its values don't come with it. `dry_run` says what would be done \
         and changes nothing",
        crate::parameters::batch,
    ),
    edit_files(
        "parameter_import",
        ui_msg!("Import Parameters"),
        &[],
        "{path, dry_run?: true, map?: {their category: ours | null}, categories?: [..], resolve?: {name: same|separate|skip}, \
         scopes?: {name: instance|type}, names?: [..], replace_categories?: true, skip_conflicts?: true} parameter definitions from a .xlsx \
         or .csv table (columns GUID, Name, Kind, Categories, Group, Description, Instance/Type, User Modifiable), a .bimparams dictionary or a Revit \
         shared parameter .txt. Answers each row's status: `create`, `modify`, `existing`, `conflict` or `skip`, with notes; `dry_run` \
         stops there. A row is matched by GUID first, so it follows a rename; one of a name taken by another GUID is a conflict until \
         `resolve` says `same` (the file's GUID means that parameter from now on), `separate` (it comes in as `name 2`) or `skip`. \
         The file's categories are matched by name, Revit's among them, and `map` settles the ones listed as `unmapped` and is kept \
         with the project; `broad` lists those that land on a wider category (all components). `categories` is for rows that name none, \
         as a shared parameter file's. A file adds categories unless `replace_categories`. A conflict stops the import unless \
         `skip_conflicts`. No element's values come from the file",
        crate::parameters::import,
        Files::Read,
    ),
    other_files(
        "parameter_export",
        ui_msg!("Export Parameters"),
        "{path, names?: [..], definitions?: [..], name?, version?} the project's parameters, those named, or the `definitions` given, to a .xlsx or .csv table or a .bimparams \
         dictionary (with its `name` and `version`). Definitions only, not values. Revit's shared parameter .txt is read, not written",
        crate::parameters::export,
        Files::Write,
    ),
    other_files(
        "dictionary",
        ui_msg!("Parameter Dictionary"),
        "{path, name?, version?, add?: [{name, kind?, description?, group?, categories?, guid?, read_only?, scope?: instance|type}], \
         names?: [project parameters], merge?: [paths], remove?: [names or GUIDs], skip_conflicts?: true} makes or changes the \
         dictionary file at `path` (.bimparams); the project isn't changed. A definition with a GUID the file has replaces it; a new one \
         gets a GUID; another GUID under a name the file has stops it unless `skip_conflicts`. `merge` takes in other files of any kind \
         `parameter_import` reads. A change counts up its `revision` and dates it `changed`. `version` is a label of the team's own. \
         Answers what the file now holds",
        crate::parameters::dictionary,
        Files::Write,
    ),
    edit_files(
        "dictionary_mount",
        ui_msg!("Load Parameter Dictionary"),
        &[],
        "{path} or {name, remove: true}: a dictionary's file loaded in the project, which remembers it and saves it as part of the \
         project; several can be. Nothing comes into the project until `parameter_import`. A dictionary moved is found by its GUID, and \
         takes its new path; another dictionary of a name already loaded is refused. `remove` is refused while a parameter comes from it",
        crate::parameters::dictionary_mount,
        // The dictionary's file, read when `path` names it; `remove` reads none.
        Files::Conditional,
    ),
    edit(
        "parameter_merge",
        ui_msg!("Merge Parameters"),
        &[],
        "{from, into, overwrite?: true} parameter `from`'s values, and the schedules, filters, tags and formulas that name it, moved to \
         `into`, of the same kind; `from` goes, and files holding its GUID mean `into` from then on. Elements holding both with different \
         values stop it unless `overwrite` takes `from`'s",
        crate::parameters::merge,
    ),
    edit(
        "parameter_purge",
        ui_msg!("Purge Parameters"),
        &[],
        "{dry_run?: true} takes out the project parameters nothing uses (no value, schedule, view filter, tag or calculated field); \
         answers the names",
        crate::parameters::purge,
    ),
    edit(
        "family_parameter_transfer",
        ui_msg!("Transfer Family Parameters"),
        &[],
        "{from, to: [families], names: [..], prefix?, suffix?, find?, replace?} a family's parameters copied to other families, with the \
         parameters their formulas read, optionally renamed. A name a family has already is skipped and listed",
        crate::parameters::family_transfer,
    ),
    edit(
        "family_parameter_add",
        ui_msg!("Add Family Parameters"),
        &[],
        "{families: [..], parameters: [{name, kind?: length|number|angle|yesno|material|text, instance?: true, value?, formula?, group?, \
         definition?: GUID}]} new parameters added to each family, all or none. A type parameter's `value` is every type's until a type \
         sets its own. `definition` ties it to a dictionary's or a project parameter's GUID, so a family's and the project's are one \
         parameter. A name a family has already is skipped and listed",
        crate::parameters::family_add,
    ),
    edit(
        "type_parameter",
        ui_msg!("Type Parameter Values"),
        &[],
        "{category, type, values?: {parameter: value | null}, copy_to?: type} or {family, type, ...}: a type's values of the project's \
         type parameters (scope `type`), which every element of the type reads; null takes one away. `copy_to` gives another type of \
         the same category the values this one has. With neither, answers the values it has",
        crate::parameters::type_parameter,
    ),
    other(
        "classification_systems",
        ui_msg!("Classification Systems"),
        "{system?: uniclass|omniclass|uniformat|masterformat|nbr15965|coclass|cci|nlsfb|cobie} the classification systems BIMCraft \
         knows: their tables, which parameters each fills, whether those are each element's or each type's and why, how a code is \
         written; COBie's fields. No table is shipped: the user loads the edition they hold with `classification_table`. Also \
         answers the tables loaded and the parameters bound to them",
        crate::classification::systems,
    ),
    edit_files(
        "classification_table",
        ui_msg!("Load Classification Table"),
        &[],
        "{path, system, table?, name?, edition?, prefix?, dry_run?} a classification table read into the project from its .csv or \
         .xlsx (columns by heading: Code or Number, Title or Description, Parent optional; or the first two), kept in the project. \
         `table` is the system's key (Ss, Pr, 23, 3E…); `system` custom with a `name` loads a table of your own. A file holding \
         several tables is cut to the one asked (`prefix`, by default the key when its codes begin with it). Again with a newer \
         edition replaces it: `dry_run` says what it adds, removes and retitles. {name, remove: true} takes it out",
        crate::classification::load_table,
        Files::Read,
    ),
    edit(
        "classification_parameters",
        ui_msg!("Load Classification Parameters"),
        &[],
        "{system, tables?: [keys], scopes?: {key: instance|type}, categories?: {key: [categories]}, cobie?: {Type: table, Space: \
         table}, sheets?: [Type, Component, Space], dry_run?} a system's parameters made in the project, with the same GUIDs in every \
         project, and bound to its tables: each table's `<table> Number` and `<table> Title` (Uniclass Ss Number…). COBie's fields \
         are made by sheet, and its Category fields take codes from the tables `cobie` names, written code: title. A table's scope \
         and categories are the system's own unless given (`classification_systems` says why each is)",
        crate::classification::make_parameters,
    ),
    edit(
        "classify",
        ui_msg!("Classify"),
        &[],
        "{assign: [{target, table? | parameter?, code | null}], dry_run?} codes written from the tables: `target` is an element's id \
         or GUID, or a type's GUID; a type parameter's code goes on the element's type. The code must be in the table its parameter \
         is bound to, and its title is written with it from the table. All or none: `dry_run` says what each would write and what \
         can't be",
        crate::classification::classify,
    ),
    other(
        "classification_brief",
        ui_msg!("Classification Brief"),
        "{tables?: [names], rows?: unclassified|all, elements?: [ids], candidates?: 60, files?: true} what an AI agent is handed to \
         classify the project: one row per type (per element for a table of each element's) with its category, family, type, \
         materials, levels, hosts, sizes and count, and for each table and category the codes most like them; its instructions and \
         the JSON Schema of the answer. Read the answer back with `classification_answer`, then write it with `classify`",
        crate::classification::brief_command,
    ),
    other(
        "classification_answer",
        ui_msg!("Read Classification Answer"),
        "{answer} an agent's answer (`{rows: [{key, table, code, confidence, reason}]}`, as JSON or the text holding it) checked \
         against the project: what can be applied, with what each holds now, and what can't and why. Nothing is written",
        crate::classification::answer_command,
    ),
    other(
        "classification_check",
        ui_msg!("Check Classification"),
        "{table?} for each parameter a table fills: how many of its elements or types are classified, which aren't, and which hold \
         a code the table doesn't (after a new edition)",
        crate::classification::check_command,
    ),
    edit(
        "project_info",
        ui_msg!("Project Information"),
        &[],
        "{name?, number?, client?, address?, status?, issue_date?, author?, organization?, organization_description?, building?, \
         params?: {parameter: value | null}}: the project's information, as Revit's Project Information. Each field is text (`\"\"` \
         empties it; only `address` has lines, by `\\n`); `name` is the project's name. `params` sets its values of the project \
         parameters for category `project` (null takes one away), as `modify` does on its element. With nothing, answers what it holds: \
         {id (none until something is set), name, the fields, params}. Sheets' title blocks show the number, client, status and issue \
         date; IFC writes the status as the project's phase, the building's name and address, and the rest in property sets",
        crate::project_info::project_info,
    )
    .menu("Manage > Project Information"),
    edit_files(
        "family",
        ui_msg!("Load Family"),
        &[],
        "{name?, category?: furniture|casework|plumbing|lighting|generic|door|window, parameters?: [{name, kind?: length|number|\
         integer|angle|area|volume|yesno|material|text|url|familytype, instance?, value?, formula?, group?: constraints|\
         construction|dimensions|graphics|identity-data|materials-and-finishes|text|visibility|electrical|mechanical|plumbing|\
         structural|data|other, shared?: guid, reporting?, of?: category}], parameter?: {name, rename?, …a parameter's \
         fields}, delete_parameter?: [name, …], types?: {type: {parameter: value}}, forms?: [{host?: {plane: guid} | {line: guid, face: \
         horizontal|vertical|start|end}, plane?: xy|xz|yz, sketch?: [{start: [a, b], end: [a, b], turn?, axis?} | {centre: [a, b], radius}, …], \
         profile?: [[a, b], …], circle?: {centre: [a, b], radius}, axis?: [[a, b], [a, b]], from?, to, material?, visible?, visibility?, \
         void?, top?: [sketch lines] (a Blend: `sketch` its base at `from`, `top` its top at `to`, each one closed loop in the \
         host plane's axes), sweep?: {profile: [sketch lines], end?: [sketch lines]} (a Sweep: `sketch` is its path, a chain of \
         lines and arcs, open or closed, or one circle, and `profile` its profile drawn square to the path, x to the right \
         looking along it and y the host's normal; with `end`, a Swept Blend: a path of one line or arc, `profile` at its start \
         and `end` at its end, one loop each), twist?: n (a Blend's top or a Swept Blend's end profile paired from its vertex n \
         on: Edit Vertices' Twist)}], symbols?: [{line?: [[x, y], …] | arc?: {centre: [x, y], radius, from?, to} | text?: {at: [x, y], height, value, align?: left|center|right} | dot?: {centre: [x, y], radius}, visible?, visibility?: {coarse?, medium?, fine?}}], form?: {id | guid, …a \
         form's fields}, symbol?: {id | guid, …a symbol's fields}, delete_form?: [id | guid, …], delete_symbol?: [id | guid, …], \
         ref_planes?: [{guid?, name?, start: [x, y, z], end: [x, y, z], up: [x, y, z], reference?: not_a_reference|strong|weak|\
         left|center_left_right|right|front|center_front_back|back|bottom|center_elevation|top, defines_origin?, subcategory?}], \
         ref_plane?: {id | guid, …a plane's fields}, delete_ref_plane?: [id | guid, …], ref_lines?: [{guid?, start: [x, y, z], \
         end: [x, y, z], host?: {plane: guid} | {line: guid, face}, reference?, subcategory?}], ref_line?: {id | guid, …}, \
         delete_ref_line?: [id | guid, …], dimensions?: [{guid?, view?: plan|ceiling|front|back|left|right, refs: [{plane: guid} | \
         {form: guid, end: start|end} | {form: guid, line: guid} | {form: guid, line: guid, point: start|end|centre} | \
         {line: guid, face: horizontal|vertical|start|end}, …], at: [x, y, z], kind?: aligned|radial|diameter, label?: parameter, \
         locked?: [{segment, length}], equal?, alignment?}], \
         dimension?: {id | guid, …a dimension's fields} (none: one added), delete_dimension?: [id | guid, …], \
         invalid_dimensions?: delete, solve?: type, \
         operation?: swing|double-swing|sliding|double-sliding|folding|fixed|sectional|roller (a door's or window's, for IFC and schedules), \
         kind?: which fixture or fitting it is, for IFC's predefined type (plumbing: wc|lav|sink|laundry|shower|bath|bidet|urinal; \
         drain: floor_drain|floor_waste|roof_drain; pipefitting: bend|tee|cross|transition|coupling; \"\" clears it), \
         ifc?: {class, predefined?, object_type?} | null (the IFC class a generic family's components go out as, which one \
         opened from IFC remembers: `IFCPLATE`, `CURTAIN_PANEL`; one IFC4 lacks goes out as a proxy that names it), \
         connectors?: [{kind: power|switch|pipe|data|earthing, name?, system?: power-balanced|power-unbalanced|switch, \
         domain?: cold|hot|waste|vent|storm|gas, flow?: in|out|both, at?: [x, y, z], direction?: [x, y, z], size?, poles?: 1-3, \
         voltage?, load_va?, power_factor?, classification?}], adaptive?: {nodes, preview?} | null, options?: {work_plane_based?, always_vertical?, cut_with_voids_when_loaded?, \
         shared?, room_calculation_point?: [x, y, z] | null, cut_in_views?: true|false|null, omniclass?: {number, title?} | \
         null} (Revit's Family Category and Parameters: each given merged over what it has, `null` back to its default; \
         `room_calculation_point` is a point in its own axes, mm, numbers or formulas over its length parameters, whose room a \
         component is in (else its insertion point's: `elements` says `room`, IFC references it in that space beside its storey); `cut_in_views` \
         overrides whether sections cut its forms, which by default its category says; `omniclass` is a number of digits and \
         dots (`23.30.20.17`) and a title, which IFC writes as a classification reference on its type; work_plane_based (off), \
         always_vertical (on) and cut_with_voids_when_loaded (off) are kept for later and change nothing yet; shared (off) makes it a \
         shared nested family (below); \
         a reply's `options` has them all), rename?, delete?: true, dry_run?, path?, definition?, save?, overwrite?: no|version|version_and_values, \
         shared_nested?: {name: project|family}, nest?: {path | definition, name?, overwrite?, shared_nested?}, nested?: [{name, family}], \
         delete_nested?: [names], nested_instances?: [...], nested_instance?: {id | guid?, family, type, host?, at?: [x, y], offset?, \
         angle?, visible?, visibility?, params?: {name: number | formula}}, delete_nested_instance?: [ids or GUIDs]} a family of \
         the project's, BIMCraft's own parametric component: created, changed, read, or loaded from the .bimf file (or the .json of earlier versions) at `path` (a \
         family as `inspect` shows it, with its `name`). Without `name` it lists the project's families, each its category and \
         how many types, forms and symbols it has; with only a `name` it reads one — its definition, each of its types' \
         parameter values worked out, and `warnings` — and changes nothing: no undo step, no file. `dry_run` reads a change the \
         same way and replies what it would do (`changes`: the parameters and types added, taken away and changed, the forms \
         and symbols replaced, patched and deleted by id, the `rename`) instead of doing it; a change that's refused comes back \
         as an error, as it would without it. `form` merges its fields over the one form of that `id` or `guid` (a `null` takes \
         a field away; its place, its id and its GUID stay), `delete_form` takes those forms away; `symbol` and `delete_symbol` \
         do the same for symbols — where `forms` and `symbols` still replace whole lists. `visibility` is Revit's Visibility \
         Settings, drawing only (IFC, schedules and `visible` are untouched; it ANDs with `visible`): {plan?, front_back?, \
         left_right?, coarse?, medium?, fine?, only_when_cut?}, each true by default but `only_when_cut`; `plan` is plans and \
         ceiling plans, cut or not; `front_back` sections and elevations looking along the family's y axis, `left_right` along \
         its x (the nearer axis); a 3D view reads only the detail levels; `only_when_cut` draws it only where a plan's cut plane \
         or a section's line passes through it. A symbol takes only the detail levels (none: medium and fine), and a nested \
         instance's are ANDed with its family's own. A void keeps cutting whatever they say. A door's leaf `{plan: false}` with \
         a symbolic swing shows the swing in plan in place of the leaf. A form patch merges `visibility` whole (`null` takes it \
         away). `parameter` edits the one parameter \
         named (or adds it), as Revit's Edit Parameter: its fields merged over it (`null` takes one away), `rename` keeping its \
         GUID with every formula, form, label and component value following it, and `instance` switched with what its types \
         and components hold moved onto them, not lost (to instance, each component takes its type's value; to type, each type \
         takes what its components agree on, refused where they don't). `delete_parameter` takes parameters away, with their \
         values, refused while a formula, form or label names one. A parameter's `kind`: lengths in mm, areas in mm² and \
         volumes in mm³ (schedules and labels show m² and m³), an `integer` whole (its formula rounds), `text` and `url` words \
         that no formula reads or works out, `familytype` a type of a family of category `of`, for nested families, holding no \
         value yet. `group` is the heading it is listed under (by default its kind's: Dimensions for lengths, areas, volumes and \
         angles, Materials and Finishes for materials, else Other). `shared` makes it a shared parameter, by a GUID that is one \
         name and one kind across the project's families (its name and kind can't change while shared); without it, it is the \
         family's own. `reporting`, a length or an angle, reads a dimension and drives none: no formula, type or component sets \
         it: a dimension labelled with it measures it, and formulas read what it measures (no label may be worked out from one). \
         `dimensions` are Revit's family dimensions (F7): each between two or more parallel references (its planes, the datums, an \
         extrusion's `start` or `end` face, a straight line of a form's sketch, `{form, line}`: the plane through it square to \
         the form's plane, a reference line's face), in order along the way it measures, drawn in `view` (which must see them \
         edge on) with its line through `at`; a line's end or a circle's centre (`point`) is measured along the others. A \
         `radial` or `diameter` one measures one circle of a sketch, seen flat in its view. A line or a form is named by its \
         GUID or its id. A `label` (one segment, a length parameter) makes the segment that parameter's value in \
         every type; `locked` keeps a segment at a length (a labelled one's lock stops dragging from changing it); `equal` keeps \
         its segments equal (EQ); `alignment` is Align's lock, two references, its segment locked at 0. Flexing a type solves \
         them: the planes, extrusion ends and sketch points they measure to take the least change from where they are drawn \
         that holds them all (a datum or a plane that defines the origin stays; a sketch's lines that meet stay joined), and \
         what is drawn on a plane moves with it; a constraint that \
         adds nothing to the others is refused as over-constrained, naming them, and a labelled length of 0 or less is refused \
         for its type. Deleting a plane, a form or a sketch line (a form given \
         again without it) takes it out of the dimensions measuring to it (a dimension left with one reference goes: \
         `deleted_dimensions`). A dimension measuring to what the family hasn't is refused, unless \
         `invalid_dimensions` is `delete` (a reload's Delete Dimension(s)); a file opened leaves it out. `solve` reads, for a \
         type, where its planes, forms' ends and sketches' lines go (a sweep's profiles in `profiles`, each in its own plane's axes) and each dimension's lengths, and changes nothing. Every reply carries `warnings`: what's \
         worth knowing and doesn't stop the change (a void cutting no solid, a form outside the opening or thicker than its \
         wall, a door's or window's plan with no symbols, a key a file at `path` holds that isn't a family's, which is left out). `definition` is a family as such a file holds it, given in place of `path` and loaded as the file would be (read strictly). On `path` or `definition`, `overwrite` chooses `no` (keep the project family), \
         `version` (replace the definition, retaining compatible values) or `version_and_values` (also use incoming values). \
         Shared parameters match by GUID across renames, other parameters by name. Omitted: legacy merge. Project-only types and instance overrides stay; incoming formulas replace the old ones. \
         Nested families (T6a): `nest` loads a family (a file or a definition) into this one, carried whole inside it; one it \
         nests already defined otherwise is refused unless `overwrite` says version or version_and_values. A nested instance places \
         one of its types on a plane of this family (`host`, by GUID or by name as the Work Plane dialog names it; Ref. Level when \
         none) at `at` in that plane's axes, `offset` along its normal and turned `angle` degrees about it; `params` sets its \
         parameters by numbers or formulas over this family's (Associate Family Parameter: `{\"W\": \"Width\"}`; a material or text \
         parameter names one of this family's of its kind, or holds the words), and its geometry is built into this family's own \
         (plans, 3D, IFC). No family nests itself, at any depth; nesting stops at 5 levels, 32 families, 256 instances. A nested \
         family whose option `shared` is on is loaded into the project with the family that nests it: one the project has \
         otherwise is kept (`shared_nested`: project, the default) or overwritten (`family`); a dry run lists them in \
         `shared_conflicts`, and one shared family is one definition across the project's families. Its forms are profiles drawn in its own axes (x along a component's \
         angle, y to its left, z up from its base): each is drawn on its `host`, a plane of the family, in that plane's own \
         axes, and swept along its normal from `from` to `to`. Every family has three datums, pinned, with the same GUIDs in \
         every family: Ref. Level (9e3c0a10-1f0b-4d8c-8a5e-0000000000a1, its xy, normal +z), Center (Front/Back) \
         (…00a2, its xz: x along +x, y up, normal -y) and Center (Left/Right) (…00a3, its yz: x along +y, y up, normal +x); \
         no host is Ref. Level. `plane` is the old shorthand for them, read as it always was: `xy` up, `xz` along +y (stored \
         on Center (Front/Back) with `from` and `to` negated), `yz` along x. `ref_planes` adds planes of its own: the line \
         `start` to `end` it is drawn as and `up`, its other direction (normal (end - start) × up; its axes x along the line, y \
         up made square to it, its origin the point of it nearest the family's origin); names are unique, each of left \
         through top is one plane's or line's, and `defines_origin` (one plane square to each of x, y and z; the datums \
         until another takes it) makes where those planes cross the insertion point the family is placed by, its forms left \
         where they are and what is placed of it (components, nested instances, doors and windows) moved so it stays put. \
         `ref_lines` are reference lines drawn on a `host` \
         (lying on it), each with four planes a form may be drawn on: `horizontal` (its host's, through it), `vertical` \
         (square to that through it), `start` and `end` (square to it at each end), their origin its start (`end`'s its \
         end). A line or a plane may carry a `pivot` (F7d; `ref_line`/`ref_plane` patch it, `null` takes it off): it keeps \
         one point of it (`at`: `start`, `end` or `{\"along\": mm}`, a plane's along the line it is drawn as) on a point \
         (`to`: `{\"planes\": [g, g]}` where two planes holding its axis cross, `{\"line\": g, \"point\": \"start\"|\"end\"}`, \
         `{\"form\": g, \"line\": g, \"point\": …}` a sketch's point, or `{\"fixed\": [x, y, z]}`) and turns about it, its axis the \
         normal of what a line is drawn on, a plane's `up`; its swing, degrees counter-clockwise from `from` (`drawn`, the \
         default, `{\"plane\": g}` or `{\"line\": g}`), is the Angle parameter `parameter`, else its own `angle` (which an angular \
         dimension may set instead), within `min` and `max` if given (a value past them is refused, naming them). What is drawn \
         on a pivoted line or plane, nested instances too, turns with it. Give a new plane or line a `guid` of your own to host forms on it in the same command; a plane or line a \
         form or line is drawn on can't be deleted, and the datums can't be moved, changed or deleted. With an \
         `axis`, a line in that plane, the profile is turned about it instead, `from` to `to` degrees (up to 360, right-handed \
         from the axis' first point toward its second; it can't cross the axis): a pipe, a bowl, a lamp shade. A form's profile is its \
         `sketch`, as Revit's Create Extrusion draws it: lines (`start` to `end`), arcs (`turn` degrees counter-clockwise from \
         start to end; negative, clockwise) and whole circles (`centre`, `radius`), in any order, each number a number or a \
         formula, joined end to end into loops: a loop inside another is a hole, several loops make one form of several solids; \
         lines that don't close, cross or overlap are refused, named. A revolve's axis is a line of its sketch with `axis: \
         true`, one at most. `profile` (corners in turn), `circle` and `axis` are shorthands, read as such lines. A `void` is no \
         solid: it cuts the solid forms listed before it that it passes through, a hole, a notch, a sink's bowl, and is never \
         seen itself (forms listed after it are whole). A `door` or `window` family stands in a wall, placed with `door` or \
         `window` and a `family`: its forms are drawn in the opening's axes (x along the wall from the middle of the opening, y \
         across it, 0 in the middle of the wall and + toward its exterior, z up from the sill), it must have length parameters \
         `Width` and `Height` (the opening it makes; `Sill Height` is a window's default sill), and its formulas read \
         `Wall Thickness`, the wall's. Sizes are mm, or \
         formulas over its parameters as Revit's are: `Width / 2`, `if(Depth > 600, 4, 2)`, with + - * / ^, < > = <= >=, if, \
         and, or, not, min, max, abs, sqrt, round, roundup, rounddown, sin, cos, tan (degrees). A parameter is each type's, or \
         with `instance` each component's. `types` merges into its types (a null takes one away); `parameters` and `forms` \
         replace its own; `material` is a material's name or a material parameter's; `visible` a yes/no parameter or formula. \
         `inspect` lists the families. A device's `connectors` say what it draws: one `power` connector at most (a second is \
         refused), `voltage` in volts, `load_va` in VA (a number or a formula over its parameters, so each type has its load; \
         `power-unbalanced` may take a list, one load for each pole), `power_factor` over 0 up to 1, and its `classification` \
         (`lighting`…); a `switch` connector carries no load; both have a `system`. A `pipe` connector is where a pipe \
         meets the family: its `domain` (cold or hot water, waste, vent, storm, gas), its `flow` (`in` as water into a basin, `out` as \
         waste from a WC, `both` the default), `at` (where it is, mm, in the family's axes: x along it, y to its left, z up from its \
         base), `direction` (the way the pipe leaves it, any length but none) and `size` (its DN, mm); a `data` or `earthing` \
         connector has `at` and may have `direction` and `size`; an electrical one may have `at` and `direction`. Each of `at`, \
         `direction` and `size` is a number or a formula over the family's parameters. A component reports them as \
         `connectors` in `elements`, with `at` and `direction` in the model, where it stands; a \
         lighting, outlet or switch family without one counts as zero load, which `inspect` warns of; `connectors` replace \
         their own, as `parameters`, `forms` and `symbols` do. The `symbols` of a family of any category are what its plan \
         draws besides its forms, in its own axes, turned and moved (and mirrored) with the component or opening and hidden at \
         coarse detail: each one `line` (points), `arc` (degrees from +x counter-clockwise, up to a full turn), `text` or `dot`, \
         one of them, with `visible` a yes/no parameter or formula. A `text` is lettered in BIMCraft's own strokes, capitals \
         `height` mm tall, `at` the middle of the line of text vertically (`align` says whether `at` is where it starts, its \
         middle or its end); its anchor moves with the component but its letters always read upright, left to right, never \
         turned or mirrored; `{Parameter Name}` in its \
         `value` is replaced by that parameter's value (a name the family lacks is refused), up to 256 characters. A `dot` is \
         a solid disc in ink of a radius above zero. Symbols draw in the plan and ceiling plan of the component's level whatever height \
         it has, and on no other level's. IFC leaves symbols out",
        family,
        Files::Conditional,
    )
    .menu("Manage > Family Editor"),
    edit(
        "symbol_set",
        ui_msg!("Load Symbol Set"),
        &[],
        "{set: arei, names?: en|nl|fr} loads a set of families that are plan symbols and nothing else, each of one type \
         `Standard` with no forms: `arei` is the Belgian AREI/RGIE's graphical symbols (Table 2.23: switches, sockets, light \
         points, appliances, sources, domotics, protection), 76 families, switches in the switch category, sockets in outlet, \
         luminaires in lighting and the rest generic. `names` is the language of their names, English, Dutch or French as the \
         source prints them; as given none, French in a French project and English otherwise. A family the project has by \
         that name stays as it is, so loading twice changes nothing; the reply lists `loaded` and `kept`. Place them as \
         components",
        symbol_set,
    ),
    edit(
        "component",
        ui_msg!("Component"),
        &["CM"],
        "{family, type?, at: [x,y], level?, angle?, offset?, mirrored?, params?: {parameter: value}, adaptive?: {frames: {number: {origin,x,y,z}}, context?}, host?: {level: name|id} | \
         {plane: name|id|GUID} | {face: {element: id|GUID, face: exterior|interior|top|bottom}}} a family's type placed, its first by default: at a point on a level, turned `angle` degrees \
         counter-clockwise, `offset` mm up from the level (none: its family's Default Elevation, unless work plane-based), and \
         with `mirrored` flipped across its own x axis; `params` sets its instance parameters (`modify` merges into them, a null \
         taking one back to the family's). A work plane-based family may go on a reference plane (`host` `plane`, Place on Work \
         Plane): `at` [x, y] is taken straight onto the plane, [x, y, z] along its normal (an upright plane needs it), `offset` \
         is its Offset from Host along the normal, `level` its Schedule Level (by default the highest level at or below it); \
         it follows the plane when the plane moves, upright or, its family not Always Vertical, tilted with the plane (a plane \
         turned about the vertical turns it too). Or on a face (Place on Face): a wall's `exterior` or `interior` side, `at` \
         [x, y, z] taken to its nearest point there; a floor's, a ceiling's or a roof's `top` or `bottom`, `at` [x, y] taken \
         straight onto it (a roof's slope or a shaped floor's plane under it); it follows the face when its host moves, turns, \
         or changes slope, thickness or type, goes with a floor, a ceiling or a roof moved or copied, and is deleted with its \
         host; one its face no longer reaches stays on the face's plane, with a warning. Always Vertical keeps it plumb on \
         every face; else it stands out along the face's normal (hanging from an underside), and on a wall's side `angle` \
         turns it from the face's level direction, so it turns with the wall. An \
         adaptive family's component is placed by its points (`adaptive`, else the family's test placement) and takes no `host` \
         plane",
        work_plane::component,
    )
    .menu("Architecture > Component"),
    edit(
        "flip",
        ui_msg!("Flip"),
        &[],
        "{ids: [wall | stair | door | window, …], hand?, facing?, cycle?} turns walls round about their location lines, as Revit's \
         flip arrows do: their exterior sides go to the other side, their doors and windows stay where they are. A stair climbs the \
         other way: from where its top was, down the same runs, landings and winders, to where its foot was. A door or a window in \
         `ids` turns over as `hand` (the hinge) or `facing` (the side it opens to or faces) says, or by `cycle`: `hand` steps a \
         door's four Opens positions, `facing` turns its face, `auto` turns each opening by what it can flip (a swing door's hand, a \
         window's face); a sliding or fixed door flips nothing. One call is one Undo step. Returns {flipped: [id,…], states: {id: \
         {hand, facing}}}",
        flip,
    ),
    edit(
        "modify",
        ui_msg!("Modify"),
        &[],
        "{id | ids: [id,…], …fields} change fields as `elements` shows them, of one element or several; `level` and `top_level` may be names. \
         `join: false` on a wall or a run turns off its joins: its ends stay square and it neither stretches with its neighbours nor pulls \
         them (Revit's Disallow Join). A wall given another `location` keeps that line where it is and moves across it; with \
         `keep: body` it stays where it is and its line moves across it instead. \
         A filled region's, a floor's or a toposolid's model pattern is set by `pattern_origin` [x, y], plan mm, where its lines start, and \
         `pattern_angle`, degrees counter-clockwise (both shown by `elements`); to put a pattern line of one on a reference \
         line, Model::align_pattern gives the `pattern_origin` that does. A sheet's `orientation` is landscape or portrait: \
         portrait swaps its paper's width and height, and the views on it keep their paper coordinates. A floor's, a \
         ceiling's, a roof's or a shaft's outline it sets is held to what `floor` says of it. For a footprint roof with \
         individual pitches, changing `slope` requires \
         `roof_slope_mode`: `inherited` keeps explicit edge pitches, `all` changes every defining edge to the new pitch (upright edges \
         and inheritance markers stay). If that moves the shared eave datum, the first call refuses with the signed change in mm; \
         repeat with `allow_eave_change: true` only after accepting that height change. No mutation or history on refusal. \
         A plan's (a level's or a plan view's) `view_range` merges \
         {top?, cut?, bottom?, depth?: mm, top_from?, bottom_from?, depth_from?: associated|above|below|unlimited|{level: \
         id|GUID}}: each plane an offset over the level it is measured from (the plan's own, the next up or down, one \
         named, or no limit); the cut plane is the plan's own level's, and a top of null from its own level is the level above. \
         The planes must run top ≥ cut plane ≥ bottom ≥ view depth where they are. A viewport's `angle` is its turn on the \
         sheet, absolute degrees counter-clockwise about its middle (0 to 360); with `ids`, a warning says when the turned \
         view or its title reaches past the paper",
        modify,
    ),
    edit(
        "match_properties",
        ui_msg!("Match Properties"),
        &["MA"],
        "{from: id, ids: [id,…]} gives the elements in `ids` the type of `from` (and, for components, its family), as Revit's Match \
         Properties does; only elements of `from`'s category take it, the rest come back in `skipped`. Returns {modified, skipped}",
        match_properties,
    ),
    edit(
        "pin",
        ui_msg!("Pin"),
        &["PN"],
        "{ids: [id,…]} pins elements where they are: `move`, `rotate`, `mirror`, `align`, `delete`, `flip`, `split`, \
         `corner`, `trim_extend`, `fillet`, `offset` with `copy` false and the detail line tools refuse them until `unpin`. \
         A pinned element is marked `pinned` in `elements` and kept in the file. Returns {pinned: [ids]}",
        pin,
    ),
    edit(
        "unpin",
        ui_msg!("Unpin"),
        &["UP"],
        "{ids: [id,…]} unpins elements that `pin` pinned, so they can be moved, drawn or deleted again; returns {unpinned: [ids]}",
        unpin,
    ),
    edit(
        "align",
        ui_msg!("Align"),
        &["AL"],
        "{id, reference: [[x,y],[x,y]], line: [[x,y],[x,y]], lock?: true, to?: id} aligns an element's picked line with a \
         reference in plan: turns by the smaller angle about the picked line's midpoint, then moves it onto the reference, keeping \
         its size. Doors and windows slide along their host wall; they cannot turn independently. With `lock`, Revit's padlock: \
         the line and the reference (of element `to`, else whatever has a line along it) are kept on one line after every \
         command, as a locked dimension keeps its length; refused when that can't hold with the other locks. Returns {aligned, \
         angle, by, line} (the picked line where it went), and the lock's id",
        align_element,
    ),
    edit(
        "dimension_value",
        ui_msg!("Dimension Value"),
        &[],
        "{id, value, segment?, hold?: start|end|both|ref} types a length into an aligned or a linear dimension's segment (the \
         first unless told), as a click on its number does: with `hold` `start` (the default), the segment's first reference \
         stays and its second moves along the dimension so the segment is `value` mm; with `end`, the second stays and the \
         first moves; with a reference {id, face?, point?}, that one stays and the other moves; a locked segment is locked \
         at it, and the other locks hold, or it is refused. For an equal dimension, `start` and `end` name its own first and \
         last reference, and every segment becomes `value` (the far end moves); `both` keeps both ends and takes only the \
         value they already divide into evenly. One wall's own length (its two ends) resizes it: both ends free or both \
         joined move evenly, one joined moves its free end; its thickness, a door's or window's width and a column's size \
         are their type's and are refused. Returns {id, moved, by, values}",
        dimension_value,
    ),
    edit(
        "move",
        ui_msg!("Move"),
        &["MV"],
        "{ids: [id,…], by: [dx, dy] | [dx, dy, dz], view?, end?: start|end} A `dz` raises what moves (lowers it, below none): \
         its offset from its level takes the rise, a door's or a window's sill, a level's elevation (a level moves only up or \
         down, and what stands on it with it); what has no height of its own (annotation, grids) moves in plan only. With a \
         section/elevation `view`, `by` is [along, up]: moves \
         its annotations in drawing coordinates, straight-wall openings in their host (refusing motion off the host), levels up \
         or down, and unhosted non-adaptive components in world coordinates. Other model kinds and `end` are refused in this mode. \
         Without `view`, moves elements in plan; walls joined to a moved wall stretch to stay \
         joined, and doors and windows slide along their walls. With `end`, only that end of one wall, one run or one grid \
         moves (a grid's other end stays, and it keeps some length). One \
         section or elevation takes `end` as the part its grips in plan move: `line` (the line it starts at, the way it \
         looks), `start` or `end` (an end along the line, while it is cropped), `far` (its far clip, changing `depth`) and, \
         an elevation, `mark` (its mark alone, anywhere: past its reference it turns round and its line comes over)",
        move_elements,
    ),
    edit(
        "wall_length",
        ui_msg!("Wall Length"),
        &[],
        "{id, value} gives one wall a length, as a temporary dimension beside it types one: both ends free or both joined \
         move evenly, one joined moves its free end alone; a curved wall keeps its turn, its end moving along its chord. \
         Returns {moved, by, length}",
        wall_length,
    ),
    edit(
        "copy",
        msg!("Copy"),
        &["CO"],
        "{ids: [id,…], by: [dx, dy] | [dx, dy, dz]} copies elements, with the doors and windows of copied walls, `dz` mm higher \
         (lower, below none) as `move` raises them; a level is copied only up or down, as a new level that much higher, named \
         after it. Returns the copies' ids",
        copy,
    ),
    other(
        "copy_to_clipboard",
        msg!("Copy to Clipboard"),
        "{ids: [id,…], view?} Revit's Copy to Clipboard (Ctrl+C): elements of any view (with the doors and windows of copied \
         walls, a stair's railings) kept as text for `paste`, here or in another BIMCraft. `view` is the one they're copied in \
         (a level's plan, a plan view, a section, an elevation, a sheet or a 3D view), which a paste by hand measures from. \
         Levels, sheets, viewports, views and schedules can't be copied and are left out. Returns {clipboard, count, left_out}; \
         the session keeps the text for a `paste` without `clipboard`",
        copy_to_clipboard,
    ),
    edit(
        "cut_to_clipboard",
        msg!("Cut to Clipboard"),
        &[],
        "{ids: [id,…], view?} Revit's Cut (Ctrl+X): `copy_to_clipboard`, and the elements deleted, in one step. Returns \
         {clipboard, count, left_out, deleted}",
        cut_to_clipboard,
    ),
    edit(
        "paste",
        msg!("Paste"),
        &[],
        "{clipboard?, mode?, view?, at?: [x, y], by?: [dx, dy], levels?: [level,…], level?, views?: [view,…]} Revit's Paste \
         (Ctrl+V) of what `copy_to_clipboard` kept (or the text `clipboard` gives, from another BIMCraft), into `view` (the open \
         one: a level's plan, a plan view, a section, an elevation, a sheet or a 3D view). `mode`: `manual` (Paste from \
         Clipboard, the default with `at` or `by`): moved `by`, or with its middle `at`, in the view's terms (a plan's x and y; a \
         section's along and up, the height taking model elements to the nearest level; a 3D view's x and y, with `level` the \
         level model elements go onto, else their own); `current_view`: view-specific \
         elements where they were in theirs, model elements onto the plan's level; `same_place`: where they were, on their \
         levels (by name or height in another project); `levels`: model elements onto each of `levels`, at the same place and \
         height over the level; `views`: view-specific elements into each of `views`; `picked_level`: model elements onto \
         `level`. `view` `{3D}` is the default 3D view, made if need be. Between views that look the same way (two plans, parallel sections) a view-specific element keeps its place \
         in the model; between others, its place in the view. A door or window copied without its wall goes into a wall there; \
         a tag, a dimension or a railing without what it names, measures or follows is left out. Returns {ids, left_out}",
        paste,
    ),
    edit(
        "rotate",
        ui_msg!("Rotate"),
        &["RO"],
        "{ids: [id,…], about?: [x, y], angle, copy?} turns elements about a point by `angle` degrees, counter-clockwise; walls \
         joined to them stay joined, and doors and windows turn with their walls. A viewport turns on its sheet about its own \
         middle (or `about`), its title staying horizontal; it is never copied or mirrored, and it turns apart from model \
         elements, though with the sheet's own notes it may",
        rotate,
    ),
    edit(
        "change_level",
        ui_msg!("Change Base Level"),
        &[],
        "{ids: [id,…], level} puts each element on `level` where it stands: its base offset (or its offset) takes up the \
         difference between the two levels, so nothing moves; a top tied to a level stays tied to it, and an unconnected \
         height stays as tall. For what stands on a level and has an offset from it: walls, floors, ceilings, roofs, \
         columns, footings, beams and the other runs, stairs, rooms, shafts, masses, toposolids, unhosted components and \
         railings, point clouds. Doors and windows (their wall's level), hosted components and group members are refused. \
         Returns {changed}",
        crate::relevel::change_level,
    ),
    edit(
        "mirror",
        ui_msg!("Mirror"),
        &["MM", "DM"],
        "{ids: [id,…], axis: [[x, y], [x, y]], copy?} mirrors elements across the line through two points; mirrored doors \
         and windows face the other way; a viewport is turned, not mirrored",
        mirror,
    ),
    edit(
        "scale_elements",
        ui_msg!("Scale"),
        &["RE"],
        "{ids: [id,…], about: [x, y], factor} makes annotation, CAD drawings, images and PDFs `factor` times their size \
         about `about`, which stays, in the terms they're drawn in (a plan's x and y; a section's or an elevation's along \
         and up). Detail lines and filled regions (their arcs' and circles' radii too), a repeating detail's path, a \
         dimension's line, a CAD import's units and an image's or a PDF's width; patterns and what a type or a family draws \
         keep their size. Model elements are scaled in plan, about `about` in plan, so a floor plan grows or shrinks \
         whole; their heights and levels stay. Walls (joined ones stay joined), grids, reference planes, room \
         separators, property lines, beams, pipes and the other runs, and floors, ceilings, roofs, shafts, toposolids and \
         masses by their outlines and sketches, `factor` times as big; rooms where their points go. Families, columns \
         and footings go where their points go and keep their size; doors and windows go along their walls, selected \
         with them, as far along as the walls grow, and families on a wall's side too; stairs and ramps move whole, \
         their railings with them; sections' and elevations' lines are scaled as grids are. Text, tags, spot \
         dimensions, groups, levels, rebar, links and viewports are left out, each with why; with nothing left to scale it is refused. `factor` is from 0.001 to 1000. Returns {scaled, \
         left_out: [{id, why}]}",
        scale_elements,
    ),
    edit(
        "corner",
        ui_msg!("Trim/Extend to Corner"),
        &["TR"],
        "{ids: [a, b], keep?: [[x, y], [x, y]]} trims or extends two walls, or two detail lines (lines or arcs), to meet where \
         their lines (or circles) cross; `keep` is a point on the part of each to keep",
        corner,
    ),
    edit(
        "offset",
        ui_msg!("Offset"),
        &["OF"],
        "{id, distance, toward: [x, y], copy?} a detail line drawn again `distance` mm beside itself on the side `toward` is, \
         arcs round the same centres, an ellipse or a spline as a spline through points within 0.05 mm of the true offset \
         (which Revit can't): a copy (the default), or with `copy` false moved",
        offset,
    ),
    edit(
        "trim_extend",
        ui_msg!("Trim/Extend Single Element"),
        &[],
        "{boundary, ids: [id, …], keep: [[x, y], …]} trims or extends each detail line of `ids` (lines and arcs) to where it \
         meets `boundary` (a detail line, a wall's location line or a grid), keeping the part of each its `keep` point is on: \
         Revit's Trim/Extend Single Element, and Multiple Elements with several",
        trim_extend,
    ),
    edit(
        "split",
        ui_msg!("Split"),
        &["SL"],
        "{id, at: [x, y]} splits a wall or a detail line in two at `at`: a wall's doors and windows go with their part; a \
         detail line of any shape splits where it passes nearest `at` (a spline by its control points exactly, one through \
         points into two through points within 0.05 mm of it), and a closed one (a circle, a whole ellipse, a closed \
         polyline) opens there instead, into one that starts and ends at `at`",
        split,
    ),
    edit(
        "join_polyline",
        ui_msg!("Join into Polyline"),
        &["PJ"],
        "{ids: [id, …]} joins detail lines of one view, lines, arcs and polylines that meet end to end, into one polyline in \
         the first's line style (closed when they come round); the first keeps its id, the rest are deleted, and a dimension \
         that measured one of the rest loses that reference (and is deleted, left with fewer than two): the reply's `notes` \
         say which",
        join_polyline,
    ),
    edit(
        "fillet",
        ui_msg!("Fillet Arc"),
        &["FL"],
        "{ids: [a, b], radius} rounds the corner where two straight detail lines, or two straight walls, meet (or would, \
         extended) with an arc of `radius` mm, in the first's line style or of the first's type: each is cut back to the arc",
        fillet,
    ),
    edit(
        "vertex",
        ui_msg!("Add/Delete Vertex"),
        &[],
        "{id, at: [x, y], delete?} a detail line (a polyline, or a spline of either kind) with a vertex more where it passes \
         nearest `at` (a spline by its control points gains a control point and keeps its shape exactly), or with `delete` \
         one fewer: the corner, control point or point passed through nearest `at`; `at` is within 100 mm of the line (of a \
         vertex, to delete one), or it is refused",
        vertex,
    ),
    edit(
        "convert_spline",
        ui_msg!("Convert Spline"),
        &[],
        "{id} a detail line that is a spline through points becomes the same curve by its control points, exactly; one by \
         its control points becomes a spline through points within 0.05 mm of it",
        convert_spline,
    ),
    edit(
        "explode",
        ui_msg!("Explode Polyline"),
        &["EX"],
        "{id} takes a detail line that is a polyline apart into a line or an arc for each segment, in its view and style; \
         the first keeps its id. Revit has no shortcut for it: EX is ours, PX being the Plumbing Fixture's on the desktop",
        explode,
    ),
    edit(
        "delete",
        ui_msg!("Delete"),
        &["DE"],
        "{ids: [id,…], keep_finishes?} deleting a wall deletes its doors and windows, deleting those their tags; a view takes its notes and \
         spot elevations, and what a spot elevation reads takes it; dimensions lose what's deleted. A room takes the floor and \
         the ceiling connected to it (see `room_finish`), unless `keep_finishes`: then they stay, as ordinary ones",
        delete,
    ),
    edit(
        "line_pattern",
        ui_msg!("Line Patterns"),
        &[],
        "{name?, segments?: [{dash: mm} | {space: mm} | \"dot\" | {dot_length: mm} | {offset: {length, count, distance}} | {wave: {length, frequency, amplitude}} | {zigzag: {length, frequency, amplitude}} | {text: {length, size, text}}, …], rename?, delete?: true} a line pattern of the project's: \
         1–32 freely ordered graphic segments, each 0.05–100 mm long on paper, so it reads the \
         same at any scale. Offsets have 2–9 lines spaced symmetrically; frequency is cycles per segment, 0.1–100; \
         amplitude and spacing are mm. Text uses bundled IBM Plex Sans, size is maximum capital height (shrinks to fit length), \
         1–256 single-line characters, following the curve. All graphics preserve the centerline. A project starts with Dash, Long Dash, Dot, Dash Dot, Hidden and Centre; Solid is a line with \
         none. `rename` renames it, the line styles using it following; `delete` takes it away, while no style uses it. \
         Without `name`, it lists every pattern",
        line_pattern,
    ),
    edit(
        "line_style",
        ui_msg!("Line Styles"),
        &[],
        "{name?, pen?, color?: \"#rrggbb\" | [r, g, b], pattern?: name | \"Solid\", rename?, delete?: true} a line style of \
         the project's, as Revit's: the pen (0, a hairline, to 16) its lines draw in, their colour (black unless told) and \
         their line pattern. A new one needs `pen`; one changed keeps what it isn't given. A project starts with Hairline, \
         Thin Lines, Medium Lines, Wide Lines, Hidden Lines, Centre Lines and Overhead Lines. `rename` renames it, the lines \
         drawn in it following; `delete` takes it away, while no line is drawn in it. Without `name`, it lists every style",
        line_style,
    )
    .menu("Manage > Line Styles"),
    edit(
        "fill_pattern",
        ui_msg!("Fill Patterns"),
        &[],
        "{name?, target?: drafting|model, lines?: [{angle, spacing, origin?: [x, y], shift?, dashes?: [mm, -mm, …]}, …], \
         drawn?: scale | null, rename?, delete?: true} a fill pattern of the project's, as Revit's (and a PAT file's): families of parallel lines, each at \
         `angle` degrees through `origin`, its lines `spacing` apart and each `shift` along from the last, whole or dashed \
         (`dashes`: a dash's length, a space's as a negative one, 0 a dot); no lines, it fills solid. A drafting pattern's \
         lengths are mm on paper, the same at any scale; a model pattern's mm in the building. A project starts with Solid \
         fill, Diagonal Up and Down, Crosshatch, Diagonal Crosshatch, Horizontal, Vertical, Sand, Brick 225 x 75 and Tile 300. \
         `rename` renames it, the region types filling with it following; `delete` takes it away while no type uses it. \
         `drawn` is the scale (1 : n, its n) of the view one made of lines (`make_fill_pattern`) was drawn in: such a one given \
         a new `target` and no `lines` is rescaled, a drafting one being the drawing on paper at that scale; null forgets it. \
         Without `name`, it lists every pattern",
        fill_pattern,
    )
    .menu("Manage > Fill Patterns"),
    edit(
        "make_fill_pattern",
        ui_msg!("Make Fill Pattern"),
        &[],
        "{ids, from: [x, y], to: [x, y], name, target?: model|drafting} a fill pattern made of the detail lines `ids` (all of \
         one view), as pyRevit's Make Pattern makes one: the rectangle between corners `from` and `to` (in the view's terms) \
         is the tile the pattern repeats, and what of the lines lies outside it is cut off. Each line becomes a family that \
         runs on into the next tiles' copies of itself; one at a slope that never meets itself again is turned to the \
         simplest slope within 0.25° that does (else the nearest, at most 48 tiles across or up). A model pattern (the \
         default) is as drawn; a drafting one is the drawing on paper, at the view's scale. The tile is 0.05 to 100000 \
         each way, and holds at most 256 lines. It returns the pattern's `name` and the `pattern`",
        make_fill_pattern,
    ),
    edit(
        "make_line_pattern",
        ui_msg!("Make Line Pattern"),
        &[],
        "{ids, from: [x, y], to: [x, y], name} a line pattern made of the detail lines `ids` (all of one view), as          `make_fill_pattern` makes a fill pattern: the line from `from` to `to` (in the view's terms) is one repeat, the lines          drawn along it are its dashes and the gaps between them its spaces. Lines that overlap are one dash, one shorter than          0.25 mm on paper is a dot, what runs past the repeat is cut off, and a line more than 2% of the repeat off it is          refused. The pattern starts with its first dash or dot, its lengths on paper at the view's scale, at most 32 pieces.          It returns the pattern's `name` and the `pattern`, which a line style then names",
        make_line_pattern,
    ),
    edit(
        "linework",
        ui_msg!("Linework"),
        &["LW"],
        "{view?, id, at: [x, y], style? | invisible?: true, remove?: true} Revit's Linework: the edge of element `id` that a \
         plan (`view`, a level's or a plan view; the lowest level's by default) draws nearest `at` (within 200 mm), drawn in \
         that view only in line style `style`, or not at all with `invisible`; `remove` takes the Linework nearest `at` off \
         that edge again (one edge, even where another lies within reach; where that edge has none, the nearest entry within \
         reach on an edge the element no longer draws, one a call). A view holds at most 2000 edges. It returns the \
         edge, `from` and `to`, or with `remove` how many were `removed`",
        linework,
    ),
    edit_files(
        "import_fill_patterns",
        ui_msg!("Import Fill Patterns"),
        &[],
        "{path | text, replace?: false} the fill patterns of a PAT file (AutoCAD's and Revit's), from the file at `path` or \
         as `text`: each `*Name` and its families of lines, in mm unless the file says `;%UNITS=INCH`, drafting unless a \
         pattern says `;%TYPE=MODEL`. A pattern the project already has is left as it is unless `replace`; one that can't \
         be a pattern (no lines, an offset of 0, dashes that are all spaces, too many families) is left out. A file is read \
         up to its first 2000 patterns. It returns those `imported`, those `left_out` (the first 100, each with why) and \
         `left_out_count`, all of them",
        import_fill_patterns,
        Files::Read,
    ),
    other_files(
        "export_crosscheck",
        ui_msg!("Export Cross-Check"),
        "{path?} the project's levels, walls (by their centre lines), floors, shafts, doors, windows and rooms as plain \
         numbers in mm, which tools/revit-crosscheck builds again in another BIM tool to hold its numbers against ours \
         (compare_crosscheck): written to `path`, or returned as `description` without it",
        export_crosscheck,
        Files::Write,
    ),
    other_files(
        "compare_crosscheck",
        ui_msg!("Compare Cross-Check"),
        "{path? | text?} another tool's numbers of the project export_crosscheck described, a table `kind,id,quantity,value` \
         (rooms' enclosed, area_m2, perimeter_m; walls' length_m, openings; floors' area_m2, volume_m3), from the file at \
         `path` or `text`, held against the project's own: how many were `compared`, those that `differ` (ours and \
         theirs), and those `only_ours` and `only_theirs`, the first 100 of each with their counts",
        compare_crosscheck,
        Files::Read,
    ),
    other_files(
        "export_fill_patterns",
        ui_msg!("Export Fill Patterns"),
        "{path?, names?: [name, …]} the project's fill patterns (those `names` says, else all but the solid ones, which a PAT \
         file can't hold) as a PAT file in mm, written to `path`, or returned as `text` without it",
        export_fill_patterns,
        Files::Write,
    ),
    edit(
        "filled_region_type",
        ui_msg!("Filled Region Types"),
        &[],
        "{name?, foreground?: pattern | null, foreground_color?, background?: pattern | null, background_color?, masking?, \
         rename?, delete?: true} a filled region type of the project's: its foreground pattern over its background one, each \
         in its colour (\"#rrggbb\" or [r, g, b], black unless told), over the paper when `masking` (it hides what's under \
         it). A new one starts with none. A project starts with Solid Black, Diagonal Up, Crosshatch, Sand, Brick and Masking. \
         `rename` renames it, its regions following; `delete` takes it away while no region is of it. Without `name`, it \
         lists every type",
        filled_region_type,
    ),
    edit(
        "filled_region",
        ui_msg!("Filled Region"),
        &["FR"],
        "{sketch: [[[x,y],[x,y]],…], view?, ceiling?, type?, line_style?: name | null} a filled region in a view (a plan, a section, an \
         elevation or a sheet, in its own terms; the lowest plan by default; `ceiling: true`, a plan's reflected ceiling plan): the loops its sketch closes into (see \
         `sketch`: any number of outlines, a loop inside one a hole, one inside that an island), filled as type `type` \
         (Solid Black unless told) says, its boundary in line style `line_style` (Thin Lines unless told; null, unseen: a \
         masking region's way). It draws over the model, under the annotation; edit its sketch with edit_boundary. A model \
         pattern starts at the region's `pattern_origin` and turns by its `pattern_angle` (see modify)",
        filled_region,
    ),
    edit(
        "create_group",
        ui_msg!("Create Group"),
        &["GP"],
        "{ids, name?, origin?: [x,y], level?, only?: model|detail} a group made of elements `ids`, as Revit's Create Group: all model elements make a \
         model group (walls with their doors and windows, floors, ceilings, roofs, rooms, columns, beams, pipes and the other runs, \
         stairs, ramps, railings, components on a level…), standing on the lowest level they name (or `level`); all of one view's \
         detail lines, filled regions, text notes and dimensions make a detail group in that view. Both kinds at once, or anything \
         else, are refused, saying what is in the way, unless `only` says which kind to make: then the rest (the other kind, what \
         no group holds, what is grouped already, and detail elements of other views than the first) is left out and listed as \
         `left_out`. So is what points at an element outside the group (a door without its \
         wall, a dimension to a line not grouped). They become type `name`'s members (Model Group 1 / Group 1… unless told) and \
         stay where they are as the members of one group of it, its origin the middle of them (or `origin`). A click on a member \
         picks the group, Tab the member (`Model::group_picks`). Returns {id, name, kind, members, left_out?}",
        crate::groups::commands::create_group,
    ),
    edit(
        "detail_group",
        ui_msg!("Place Detail Group"),
        &[],
        "{type, at: [x,y], angle?, mirrored?, view?} a detail group of type `type` placed in a view (the lowest plan by \
         default): its members made there with their origin at `at`, turned `angle` degrees counter-clockwise, mirrored across \
         their x axis first when `mirrored`. Move, copy, rotate, mirror and delete take it whole; `ceiling: true` is refused: a \
         ceiling plan takes no detail groups yet. Returns {id, members}",
        crate::groups::commands::detail_group,
    ),
    edit(
        "model_group",
        ui_msg!("Place Model Group"),
        &["MG"],
        "{type, at: [x,y], angle?, mirrored?, level? | levels?: [level, …], flexible?} a model group of type `type` placed \
         with its origin at `at`, turned and mirrored as `detail_group`, on `level` (the lowest by default), or one on each of \
         `levels`, as Revit's Paste Aligned to Selected Levels. A member naming a level above the group's own names the level as \
         many storeys up from where it is placed. A group that isn't `flexible` is placed only where those storeys are as high \
         as its type's; a flexible one anywhere, its members' tops reaching the levels there. Returns {id | ids, members}",
        crate::groups::commands::model_group,
    ),
    edit(
        "repeating_detail",
        ui_msg!("Repeating Detail"),
        &[],
        "{type, start: [x,y], end: [x,y], spacing, mirrored?, view?} detail group `type` repeated along the line from \
         `start` to `end`, every `spacing` mm from `start` (at most 2000 of them), each turned along the line, as Revit's \
         Repeating Detail Component: brick coursing, blocking, batt ties. A view draws up to 10000 group members in all (a \
         repeat places each member of the type again), so a type of 100 members repeats up to 100 times. `ceiling: true` is \
         refused: a ceiling plan takes no repeating details yet. Returns {id, count}",
        repeating_detail,
    ),
    edit(
        "ungroup",
        ui_msg!("Ungroup"),
        &["UG"],
        "{id | ids} each group's members as plain elements again, where they are; the group goes, its type stays. Returns {ids}",
        crate::groups::commands::ungroup,
    ),
    edit(
        "group_type",
        ui_msg!("Groups"),
        &[],
        "{name?, kind?: model|detail, rename?, delete?: true} a group type (detail unless `kind` or the name says model): \
         `rename` renames it, its groups following; `delete` takes it away while none of it is placed. Without `name`, it lists \
         each kind's types with their members and how many are placed: {groups (detail), model_groups}",
        crate::groups::commands::group_type,
    ),
    edit(
        "exclude_member",
        ui_msg!("Exclude"),
        // EX is Explode Polyline's.
        &["EM"],
        "{ids} members of groups taken out of their groups here, as Revit's Exclude: each element goes (a wall with its doors \
         and windows), and its group remembers it, never a change to its type; `restore_excluded` puts it back. Returns {excluded}",
        crate::groups::commands::exclude_member,
    ),
    edit(
        "restore_excluded",
        ui_msg!("Restore All Excluded"),
        &["RA"],
        "{id | ids} every excluded member of groups `ids` put back as their type has it. Returns {restored, ids}",
        crate::groups::commands::restore_excluded,
    ),
    Command {
        id: "edit_group",
        label: ui_msg!("Edit Group"),
        // Revit's EG is the Earthing Electrode's on the desktop.
        aliases: &["GE"],
        params: "{id} starts editing group `id`, as Revit's Edit Group: its members change freely (one changed outside it is a \
                 conflict), and what is made meanwhile of its kind (in its view, for a detail group) joins it; `add_to_group` and \
                 `remove_from_group` add elements and take members out, `finish_group` makes its type what it now is and places \
                 every other group of it again, `cancel_group` puts the project back as it was. Returns {editing, members}",
        run: crate::groups::commands::edit_group,
        undoable: false,
        menu: None,
        files: Files::None,
    },
    other(
        "add_to_group",
        ui_msg!("Add to Group"),
        "{ids} in Edit Group: elements of the group's kind (and view) that join it at Finish. Returns {adding}",
        crate::groups::commands::add_to_group,
    ),
    other(
        "remove_from_group",
        ui_msg!("Remove from Group"),
        "{ids} in Edit Group: members that leave it at Finish, staying as plain elements; the same members of every other group \
         of its type go. Returns {removing}",
        crate::groups::commands::remove_from_group,
    ),
    edit(
        "finish_group",
        ui_msg!("Finish Group"),
        &[],
        "{} ends Edit Group: the group's type becomes what the group now is (what was removed out, what was added in), and every \
         other group of the type is placed again. Returns {finished, members, removed, updated}",
        crate::groups::commands::finish_group,
    ),
    other(
        "cancel_group",
        ui_msg!("Cancel Group"),
        "{} ends Edit Group with the project as it was when it began; the steps meanwhile are forgotten",
        crate::groups::commands::cancel_group,
    ),
    other(
        "resolve_group",
        ui_msg!("Resolve Group Conflict"),
        "{fix: ungroup|new_type, command, params} runs `command` with `params` doing `fix` with every group it would change from \
         inside (an error starting `group conflict` refuses it otherwise), as Revit asks: `ungroup` makes those groups plain \
         elements first, keeping the change; `new_type` makes each a group type of its own as it now stands (Create New Type). \
         One undo step, the command's. Returns what the command returns",
        crate::groups::commands::resolve_group,
    ),
    edit(
        "detail_line",
        ui_msg!("Detail Line"),
        &["DL"],
        "{view?, ceiling?, style?, and a curve: `points` [[x, y], …] (with `arcs`, each segment's turn in degrees counter-clockwise, \
         and `closed`), `start` and `end` (with `arc` degrees or a `through` point), `centre` and `radius` (a circle), \
         `centre` and `radii` [a, b] (an ellipse, with `angle` degrees and `span` [from, to] degrees for part of one), \
         `control` [[x, y], …] (a spline by its control points, with `knots`), or `fit` [[x, y], …] (a spline through them, \
         with `start_tangent` and `end_tangent`)} a detail line in a view, by name or id, in the view's own terms: a \
         level's plan (the lowest by default; plan mm; `ceiling: true`, its reflected ceiling plan), a section or an \
         elevation (along its line from its start, and up) or a sheet by number (paper mm). It draws in line style `style` (Thin Lines unless told), only in its view, and \
         goes with it; with `insulation`, a width in mm, it draws as batt insulation along its curve, as Revit's Insulation; \
         with `centre_mark` true, a small cross marks the centre of its arcs, circle or ellipse; with `cloud`, an arc length \
         in mm, it draws as a revision cloud's scallops along it (outward round a loop, a scallop ending at each corner), of \
         `revision` (any text, a label kept with the cloud and listed by `elements`; nothing else reads it); a line is \
         insulation or a cloud, not both. An \
         arc, a circle or an ellipse lies within 1,000 km of the origin (an arc of 359.9999999999° is a circle of radius \
         5.7e14 mm, and is refused), and a polyline's arcs take no more than 8,192 points to draw within 0.25 mm: 10,000 \
         arcs of 175° are refused",
        detail_line,
    ),
    edit(
        "delete_type",
        ui_msg!("Delete Type"),
        &[],
        "{category?: wall|floor|door|window|column|roof|ceiling|railing|…|grid, family?, type?} deletes a type of a category \
         (`category` and `type`), a family (`family`) or one of a family's types (`family` and `type`), as Revit's Delete on one \
         in the Project Browser does; refused while an element uses it (it says how many), and for the last type of a \
         category or of a family",
        delete_type,
    ),
    edit(
        "rename_type",
        ui_msg!("Rename Type"),
        &[],
        "{category?: wall|floor|door|window|column|roof|ceiling|railing|…|grid, family?, type, name} renames a type of a category \
         (`category` and `type`) or one of a family's types (`family` and `type`) to `name`, as Rename in Type Properties does: \
         the elements of it, and what else names it, follow, and it keeps its GUID; refused for a name another type of it has. \
         Text types and filled region types rename with `rename` on `text_type` and `filled_region_type`",
        rename_type,
    ),
    edit(
        "purge",
        ui_msg!("Purge Unused"),
        &["PU"],
        "{kinds?: [type|family|material|picture|filter|template|titleblock, …], keep?: [{kind, name}, …], dry_run?} takes out what \
         nothing uses, again for what that leaves unused: types and families unless `kinds` says; a category keeps a type and a \
         family a type; `keep` names entries to leave, as `removed` lists them (`{\"kind\": \"wall type\", \"name\": …}`), and \
         what they use stays with them (a family kept keeps its types); with `dry_run` it lists what would go and changes nothing",
        purge,
    )
    .menu("Manage > Purge Unused"),
    edit(
        "line_weights",
        ui_msg!("Line Weights"),
        &[],
        "{model?: [{scale, widths}, …], annotation?: [16 widths], reset?: true} the project's line weights, as Revit's \
         Manage > Line Weights: what each pen draws on paper, mm. `model` gives, whole, the model's pens 1 to 16 at each of \
         its scales (1 to 32 of them, 1 : `scale`): a view draws its walls, doors, patterns and the rest of the model in the \
         column of the scale nearest its own (by how many times finer or coarser; the finer of two as near). `annotation` \
         gives the 16 pens that dimensions, tags, text, grids, levels and marks draw in, at any scale. Each width is 0.01 to \
         20 mm; pen 0 is always a hairline. `reset` goes back to what a project in its units starts with (the model's pens \
         wider at finer scales; at 1 : 100, pen 4 is 0.18 mm and pen 10 0.35 mm). Without any, it says what they are, each \
         scale named as the project's units name it, and `own` whether the project has set them. Under a built-in technical \
         standard they are read-only: `custom_standard` makes a copy where they are the project's to change",
        line_weights,
    )
    .menu("Manage > Line Weights"),
    edit(
        "halftone",
        ui_msg!("Halftone/Underlay"),
        &[],
        "{fade?: 1..100} how far toward the paper halftone draws, percent, as Revit's Halftone/Underlay: what Visibility/Graphics \
         marks Halftone, a linked model, and what a plan sees between its view range's bottom and its view depth (the \
         underlay), every line and fill of it lightened, still seen. 50, as a project starts, is halfway; 100 is the paper. \
         Without `fade`, it says what it is. Says `fade`",
        halftone,
    )
    .menu("Manage > Annotation Settings > Halftone/Underlay"),
    edit(
        "object_styles",
        ui_msg!("Object Styles"),
        &[],
        "{categories?: {category: {projection?: pen, cut?: pen}, …}, reset?: true} the project's object styles, as Revit's \
         Manage > Object Styles: the pen (0, a hairline, to 16) each model category draws its lines in where it is seen \
         (`projection`) and where a view cuts it (`cut`), in every plan and section; a view's Visibility/Graphics overrides \
         them. A category given keeps the pen it isn't given. The rest of an element's lines keep their own: a compound \
         wall's layers, a door's jambs, a stair's walk line. `reset` goes back to what a project starts with (cut pen 10 and \
         seen pen 4; a door's and a window's cut 6, a railing seen 6, a mass 4 both). Without either, it says each model \
         category's, `own` whether the project has set it apart. A door's and a window's subcategory `dooropening` and \
         `windowopening` (the swing, the opening lines) are rows too, drawing in their category's pens until given their own. Under \
         a built-in technical standard the categories it names are read-only: `custom_standard` makes a copy",
        object_styles,
    )
    .menu("Manage > Object Styles"),
    edit(
        "units",
        ui_msg!("Project Units"),
        &["UN"],
        "{length?: mm|cm|m|in|ft|ft-in, decimals?: 0..5|null, rounding?: 1..6|null, signs?: {positive: always|never, zero: signed|plain, suffix?: true|false, text?: string}|null, area?: mm2|cm2|m2|in2|ft2|null, volume?: mm3|cm3|m3|in3|ft3|null, slope?: deg|percent|null, mass_density?: kg-m3|lb-ft3|null, time?: s|min|h|null, speed?: m-s|km-h|ft-s|mph|null, currency?: string|null} how drawings, schedules and the desktop show lengths, and read typed ones: \
         millimetres, centimetres, metres, fractional inches, decimal feet, or feet and fractional inches (to 1/16\"); areas \
         in m², or ft² with inches and feet. The model, and every command, keep millimetres. `decimals` is how many places \
         after the point lengths show, in what the project's units allow: metres and feet 0 to 5, centimetres 0 to 4, \
         millimetres 0 to 3 (so 3 mm in metres can show as 0.003, not 0.00); null, or the fewest, is what drawings have always \
         shown (metres 2, centimetres 1, millimetres 0, feet 2). Inches and feet-inches show fractions of an inch: 0 is a whole inch, 4 a sixteenth. It is kept \
         with the project, and starts again at its fewest when `length` changes and no `decimals` comes with it. `rounding` rounds \
         before that: 1 to the nearest 10, 2 to 100, 3 to 1000 in the project's units (`10`, `100`, `1000`); null, not. Typed \
         lengths are read exactly whatever it is. `signs` is the sign of positives (`always` puts `+` before it) and of zero \
         (`signed` writes `±`); `suffix` puts the sign after the number, and `text` stands outside it, as Dutch \
         elevations write P+3000 before the number and 3000+P after it; absent leaves it, null resets it to what each kind of value has always shown. `area`, `volume`, \
         `slope`, `mass_density`, `time` and `speed` set each kind's own unit (`area` mm2, cm2, m2, in2 or ft2; `volume` mm3, \
         cm3, m3, in3 or ft3; `slope` deg or percent; `mass_density` kg-m3 or lb-ft3; `time` s, min or h; `speed` m-s, km-h, \
         ft-s or mph); `currency` is the symbol money is shown in; absent leaves one, null resets it to what the length units \
         imply. `format` sets one kind's own format: {quantity: length|area|volume|angle|slope|mass_density|time|speed|currency, \
         show_units?, positive?: always|never, zero?: signed|plain, suffix?, text?, suppress_trailing_zeros?, suppress_zero_feet?, digit_grouping?, \
         suppress_spaces?, symbol?}; null leaves a value. Says `length`, `decimals` (the places shown, null for inches and feet-inches), \
         `rounding`, `signs` (null when each kind keeps its own) and `display` (the other kinds' units and formats)",
        units,
    )
    .menu("Manage > Project Units"),
    edit(
        "room_area",
        ui_msg!("Area and Volume Computations"),
        &[],
        "{at?: centre|finish} where the project measures its rooms' areas, perimeters and IFC spaces, as Revit's Area and \
         Volume Computations: at the walls' centre lines (`centre`, as a project starts) or at their finish faces \
         (`finish`, the floor inside the walls: the área útil Brazilian codes ask for). Rooms keep their points; only their \
         measured outline changes. IFC spaces carry both areas in Qto_SpaceBaseQuantities whichever is chosen",
        room_area,
    )
    .menu("Manage > Room Area Computation"),
    edit(
        "georeference",
        ui_msg!("Project Location"),
        &[],
        "{crs?, eastings?, northings?, height?, rotation?, scale?, description?, geodetic_datum?, vertical_datum?, map_projection?, \
         map_zone?, clear?: true} where the project lies on a map, as IFC's map conversion to a projected coordinate reference \
         system: the CRS by name (an EPSG code, `EPSG:31983`; \"\" for none, a local grid) and what else is known of it, the map \
         point of the project's internal origin (`eastings`, `northings`, `height`, mm), how far the project's x axis is turned \
         from the map's east (`rotation`, degrees counterclockwise: true north east of project north) and a distance on the map \
         over the same in the project (`scale`, 1 as it starts; in plan only, heights stay true). It is the active site: \
         `location` names it and keeps others, and says it at the Survey Point. Any field makes one; what isn't given keeps its \
         value. `clear` takes it away. With nothing, it says it (null for none). A projected EPSG code this version knows is the \
         site's map system: it names itself as the description, and WGS84 (`convert_coordinates`, `location`'s `latitude` and \
         `longitude`) and a map unit other than the metre go through it. `search` (with `limit`, 20 by default) finds systems \
         whose code it is or whose name has all its words (`found`), and the countries and cities it names (`places`: \
         \"São Paulo\", \"paulo brasil\", \"Alemania\", accents aside), each with its `longitude`, `latitude` and the `systems` \
         surveys there use, the one to pick first: the national grid, the place's zone on the country's datum, the zone on WGS 84, \
         each with `why`; it changes nothing. \
         IFC import keeps the file's (moved with the model where the import brings it near the origin) and export writes it back as \
         IfcMapConversion to an IfcProjectedCRS in metres; the model's own coordinates and drawings don't move",
        georeference,
    ),
    edit(
        "language",
        ui_msg!("Project Language"),
        &[],
        "{code?: en|pt|es|sv|cs|fr|de|nl|it|pl|vi} the language the project's drawings speak (a stair's UP, a title block's SCALE, a \
         schedule's headings) and new names come in (levels, sections, elevations, sheets, rooms, schedules): English, Brazilian \
         Portuguese, Spanish, Swedish, Czech, French, German, Dutch, Italian, Polish or Vietnamese. What's already named stays named",
        language,
    )
    .menu("Manage > Project Language"),
    edit(
        "custom_standard",
        ui_msg!("Custom Technical Standard"),
        &[],
        "{name?, like?, from_project?, set?, rename?, delete?: true, …fields} a technical standard of the project's own, which is \
         editable where a built-in one (NBR, ISO, ANSI, EU, JIS, UA) is read-only. Without `name`, it lists the project's standards and the \
         built-ins. A new one starts from `like` (a built-in code or one of the project's, ISO when none) and takes the fields given: \
         `region`, `governing_body`, `references`, `description`, `projection` (FirstAngle|ThirdAngle, or first|third), `default_units`, `sheets` (paper size: \
         {left, top, right, bottom, title_width, title_height, folding_marks}), `line_weights`, `object_styles`, `dimension_style`, \
         `dimension_type_name`, `dimension_type` (every setting of a project dimension type), `level_heads`, \
         `level_type_name`, `spot_elevations`, `spot_type_name`, `section_types`, `section_type_name`, `elevation_types`, \
         `elevation_type_name`, `text_types`, `text_type_name`, `annotation_families`, `title_block_name` and `title_block` \
         (a title block's width, height, font, lines, texts and fields). A new one names its dimension, level head, spot \
         elevation, section, elevation, text types, annotation families and title block after itself (… – Standard, \
         … – Level Head, … – Spot Elevation, … – Section, … – Elevation, … – Text 2.5, … – Section Head, … – Title Block). `from_project: true` starts it with the project's current pens, \
         object styles and types, \
         so switching to it changes no drawing. `set: true` makes it the project's standard and applies it. `rename` renames it, \
         everything that names it following; `delete` takes it away while the project doesn't follow it and no standard is based on it. \
         Editing the project's active standard writes its pens, styles and types back into both the standard and the project",
        custom_standard,
    )
    .menu("Manage > Technical Standards"),
    other_files(
        "custom_standard_export",
        ui_msg!("Export Standard"),
        "{name, path} writes a technical standard of the project's as a .bimstd file (JSON), to share or open in another project",
        custom_standard_export,
        Files::Write,
    )
    .menu("Manage > Technical Standards"),
    edit_files(
        "custom_standard_import",
        ui_msg!("Import Standard"),
        &[],
        "{path, name?, set?, replace?} reads a .bimstd file into the project as a technical standard of its own: `name` renames \
         it, `replace: true` writes over one of the same name, and `set: true` makes it the project's standard and applies it",
        custom_standard_import,
        Files::Read,
    )
    .menu("Manage > Technical Standards"),
    edit(
        "standard",
        ui_msg!("Technical Standards"),
        &[],
        "{set?: nbr|iso|ansi|eu|jis|<one of the project's>, adapt_all?: bool, adapt_line_weights?: bool, \
         adapt_object_styles?: bool, adapt_units?: bool, adapt_annotation_types?: bool, adopt_dimension_types?: bool} configures the project's technical standard \
         (NBR, ISO, ANSI, EU, JIS, UA — ДСТУ Б А.2.4-4:2009, or one of its own: `custom_standard` makes and edits those) and adapts line weights (pens), sheet \
         layouts, object styles, annotation types and units. A built-in standard is read-only in a project: its pens, object styles, \
         sheet margins and annotation types (level heads, spot elevations, section and elevation types, and text types) and the title block it owns \
         change only in a copy of the project's. `adopt_dimension_types` keeps the standard's dimension type in the project, gives it to \
         every dimension, level, spot elevation, section and elevation already drawn, and refuses another type while it is on; it keeps \
         its state unless given, so `standard {set}` alone changes no dimension. NBR includes NBR 16861, NBR 16752, NBR 17006, \
         NBR 17067, NBR 17068, and NBR 6492. The numbers each standard sets came with the contribution that added them and have not \
         been checked against the standards named. Without `set`, reports the current standard, whether it is read-only and where the \
         project differs from it, and the available standards",
        standard,
    )
    .menu("Manage > Technical Standards"),
    edit(
        "building_code",
        ui_msg!("Building Codes"),
        &[],
        "{discipline?: architectural|structural|electrical|mechanical|plumbing, set?, amendments?: [code, …], keep_rules?: bool, \
         rules?: {section: {rule: value, …}, …}, stairs?: {…}, reset?: true|section, save?: name, delete?: name, amend?: code, \
         create?: name, over?: code} the project's \
         building code for one discipline (architectural where none is named), apart from its technical standard, which is about \
         drafting. A code is BIMCraft's (`data/codes/`) or one of the project's own; its rules are grouped in sections (`code_rules` \
         lists them: stairs, ramps, rooms…; plumbing's fixtures, cold_water, drainage…). `set` chooses the base code and brings its \
         rules, unless `keep_rules` keeps the project's changes; `amendments` lays codes over it in the order given, the last \
         winning (a fire brigade's instruction over a standard, a member's document over its group's), each amending the base or \
         another amendment given. `rules` changes rules for the project (a state's or a city's numbers), each by its name in its \
         section, whole: a table is given whole; `stairs` is `rules.stairs`. With `amend` (one of the amendments held), `rules` \
         and `reset` change that amendment instead: one of BIMCraft's becomes the project's copy under its name (reset whole, the \
         library's again), and a rule set to null leaves it. `create` makes an empty amendment of the project's own over the \
         base (or the code `over` names), which `amendments` then chooses. The architectural stairs' rules, mm: `riser` and `going` a new stair starts with; \
         `riser_min`, `riser_max`, `going_min`, `going_max`; `step_min`, `step_max` (two risers and a going); `width_min`; \
         `headroom`; `flight_rise_max` and `flight_risers_max`; `landing_rule` (`width`, `fixed` or `step`) and `landing_length`; \
         `winders`, `walk_line` (`centre` or `narrow_side`), `walk_line_offset`, `winder_going_min`, `winder_narrow_min`; \
         `nosing_min`, `nosing_max`; `open_risers`; `uniformity`; `handrail_min`, `handrail_max`; `guard_min`. `reset` takes the \
         project's changes away, all or a section's. `save`: \"name\" keeps the rules in force as a code of the project's own and \
         holds the project to it; `delete`: \"name\" takes one away (a project held to it keeps its rules; one holding a \
         utility's or a country's method is refused while the project is held to it). The editions of the \
         codes chosen are pinned: a newer edition in the library changes nothing until the code is chosen again \
         (`editions_gone` says where the library no longer has the edition pinned). Nothing is refused for breaking a rule: \
         `code_check` reports it. The reply gives the base `code`, `name`, `edition`, `references`, `note`, `amendments`, the \
         rules in force by section (`sections`), what the project changed (`changes`), `all` the codes it may choose, and for \
         the architectural discipline `stairs` and `changed` (the stair rules changed). Unless a code says it was `checked`, its \
         numbers are unchecked",
        building_code,
    )
    .menu("Manage > Building Codes"),
    other_files(
        "building_code_export",
        ui_msg!("Export Building Code"),
        "{path, discipline?, all?: bool, code?, name?} writes building codes as an XML file, to hand to another project or office: \
         the discipline's rules in force (base, amendments and the project's changes, each rule with its source), or the one \
         `code` names, or with `all` the five disciplines' in one file; `name` is what the file calls it (a code BIMCraft has \
         needs another name to be read back). A <section> for each section, a <rule name value/> for each rule (mm), a table \
         as <rule name json/>",
        building_code_export,
        Files::Write,
    ),
    edit_files(
        "building_code_import",
        ui_msg!("Import Building Code"),
        &[],
        "{path, name?, set?: bool} reads building codes from an XML file `building_code_export` wrote (one, or a file of all \
         five; or #386's stairs-only file, or one written by hand: <building-code name=\"…\"><stairs><rule name=\"riser_max\" \
         value=\"180\"/>…</stairs></building-code>) and keeps each as one of the project's own, under its name or, the first, \
         `name`. A rule the file leaves out is the code's it is based on (else the discipline's default), and what it holds that \
         this version doesn't know is listed as `left_out`. `set` holds the project to them: a base is chosen, an amendment laid \
         over it",
        building_code_import,
        Files::Read,
    ),
    other(
        "code_rules",
        ui_msg!("Building Code Rules"),
        "{discipline?, section?} the rules in force for a discipline (architectural where none is named), by section: each \
         `rule`, its `value`, where it comes `from` (the base, an amendment, the library where none of the project's codes has the \
         section, or the project), its `source` (the document, item and page) and its `kind` (requirement, recommendation, \
         practice, assumption, historical, forgiving). Each section says what `read_by` it (commands and checks) and whether it is \
         a `reference` only, which nothing checks yet",
        code_rules,
    ),
    edit(
        "site_climate",
        ui_msg!("Site and Climate"),
        &[],
        "{rain_intensity?, rain_return_period?, thunderstorms?: AQ1|AQ2|AQ3, wind_speed?, ground_snow?, seismic_zone?, \
         frost_depth?, climate_zone?, altitude?, cooling_design?, heating_design?, sources?: {key: text}} the numbers a code's \
         maps give for the project's place, shared by every discipline: rainfall mm/h for its return period in years, basic wind \
         speed m/s, ground snow kN/m², frost depth mm, altitude m, outdoor design temperatures °C; `sources` says, for each, the \
         map or table it was read from. `null` takes one away. `storm_size` reads the rain and `dps_check` the thunderstorms \
         when they aren't given",
        site_climate,
    ),
    other(
        "code_check",
        ui_msg!("Check Building Codes"),
        "{ids?: [id, …]} where elements are outside the project's building codes: for each element (those in `ids`, else all) \
         that is outside a rule, its `id`, `category` and `findings`, each the `rule` broken, the element's `value`, the rule's \
         `limit` and a `message` saying what to change; `count` is how many in all. Stairs today. It reads and never changes \
         an element: what is outside a rule is still built",
        code_check,
    ),
    edit(
        "stair_sketch",
        ui_msg!("Convert Stair to Sketch"),
        &[],
        "{id} makes stair `id`, made by its runs, landings and winders, a stair drawn by hand: a `sketch` of its risers, each a \
         line where it is, the landings and winders the outlines of the treads after them. It looks as it did; from then on any \
         riser is moved by its ends (`modify` with `sketch`), and it has no `landings`. A spiral converts too, each tread its \
         wedge. One round an arc, or with a landing at its foot, isn't converted yet. With `back`: true, a stair converted \
         this way is made the stair it was again (what was done to its sketch since is lost)",
        stair_sketch,
    ),
    edit(
        "stair_opening",
        ui_msg!("Stair Opening"),
        &[],
        "{id, headroom?} cuts the floors over stair `id` open where they leave less than the headroom over its steps (the \
         building code's, or `headroom` mm): a shaft through each such floor alone, round the steps short of it. The reply \
         names the `floors` and the `shafts` made; none when the stair has its headroom. The shafts are elements of their own: \
         they stay where they are when the stair changes, to be deleted and made again. `margin` (mm, 0 to 2000) makes each opening \
         reach that far past the steps all round",
        stair_opening,
    ),
    edit(
        "stair_solve",
        ui_msg!("Solve Stair"),
        &[],
        "{id, lock?: [risers | tread | width | landings, …], apply?: n} the stairs nearest stair `id` that are inside the project's \
         building code, the one that changes least first: each a count of `risers` and their height `riser`, a `tread`, a `width` \
         and `landings`, with its `changes` said and the `findings` it would still have (none for one that fits; when none fits, \
         the nearest three). `lock` names what stays as it is. A stair already inside the rules answers `inside`: true and no \
         proposals. `apply`: n makes the stair the nth proposal",
        stair_solve,
    ),
    other(
        "stair_check",
        ui_msg!("Check Stairs"),
        "{ids?: [id, …]} where stairs are outside the project's building code (`building_code`): for each stair (those in `ids`, \
         else all) its `risers`, `riser` and `going` (mm), `step` (two risers and a going) and `findings`, each the `rule` broken, \
         the stair's `value`, the rule's `limit` and a `message` saying what to change; `count` is how many findings there are in \
         all. It reads and never changes a stair: one outside the rules is still built",
        stair_check,
    ),
    edit(
        "frame",
        ui_msg!("Framing"),
        &[],
        "{ids | id, type?, angle?} frames walls, floors and roofs: gives each wall's type (every wall of it), each floor and each roof a framing type (`type`, one of the project's, see \
         `type` {category: framing}; else the project's default: a new project has `2x4 @ 406` and `KVH 60x160 @ 625`, both of \
         Pine, and one with none is given `2x4 @ 406`), and \
         each floor its joists' direction where `angle` is given (degrees from +x, the way they run; none, square to the \
         floor's longest edge, spanning the short way; a roof's rafters run up each of its slopes, and a flat roof's square to \
         its longest edge). A wall's studs, plates, kings, jacks, headers, sills, cripples and blocking, a floor's joists, \
         rims, trimmers, headers and blocking, and a roof's rafters, ridge boards, rims, trimmers, headers and blocking, are \
         then worked out from it whenever they're asked for (`framing`), never stored: moving a window, an opening, a beam \
         under a floor or a roof or a wall on it, changing a height or a slope or editing the framing type changes them. A \
         framed wall is straight, of a wall type with a structure layer marked `framed` (the members stand in it, as deep \
         across the wall as the framing type's `depth`, to which the layer is set: 89 mm for 2x4s), and its headers' plies fit that layer; a framed floor is \
         flat (no slope, no edited shape) and of a floor type with a structure layer (its joists as deep as it is thick: 184 \
         mm for 2x8s); a framed roof is by footprint (not by extrusion, no edited shape) and of a roof type with a structure \
         layer (its rafters as deep square to the slope as it is thick: 235 mm for 2x10s); otherwise it's refused, saying \
         why. What the rules can't frame is framed more simply or left out, never without a warning: an opening with no room \
         for its kings, jacks, header and sill; a floor's or roof's opening too near its edge, another opening or its \
         trimmers (its joists or rafters end at it), a wall over one, a piece too short, nothing bearing them; a roof's hips \
         and valleys (no hip or valley rafter is made: the rafters end at them), a piece of rafter longer than the longest \
         stock that no splice over what bears it avoids. A floor's joists are cut over each beam or straight wall under it whose top is \
         within 10 mm of their underside; a roof's rafters rest on each wall and beam under them so (at either face of it, or \
         at its centre within that and half its width times the slope) and are cut only where longer than the longest stock: \
         over those supports into the fewest pieces it holds (each along the slope with its laps), of those splits the one \
         whose longest piece is shortest (ties: nearest the eave), or where none keeps to the stock the one whose longest \
         piece is shortest, each piece too long warned of. At a square corner of two framed walls the one of \
         the lower GUID runs through. `modify` {id, framing: name | null, framing_angle?} does the same for one floor or roof; a wall type's `framing` is \
         set with `type` {category: wall, name, framing}. Replies with \
         the walls, floors and roofs, the type, how many members they have and the `warnings`, each naming its host",
        crate::framing::frame,
    )
    .menu("Structure > Framing"),
    edit(
        "framing_system",
        ui_msg!("Framing System"),
        &[],
        "{id? | name?, host?, path?, at?, envelope?, outline?, holes?, type?, kind: wall|joists|rafters|manual, rule?, generate?, members?} a \
         framing system, made or changed: the owner of a set of framing members (`framing_members`). `kind` says what it frames: a `wall` \
         system's `host` is a wall, a `joists` system's a floor, a `rafters` system's a roof (or a `path` between two points for joists \
         and rafters); a `manual` system has none. `host` and `path` are never both given. `at` is a manual system's plan point, \
         `envelope` its editable 3D box after its grips are dragged and `outline` its arbitrary plan contour; without either its \
         contour follows its host, path or members. `holes` are holes in an `outline` (simple rings inside it), with no members laid \
         in them. `rule` is what the framing is made to (`framing_type`, `spacing`, `thickness`, \
         `depth`, `header_height`, `openings`, `direction`, `offset`, `length`, `material`, `density`). `generate: true` works the rule \
         out into members: a framed host's computed studs, joists or rafters where it has one, else a grid across its contour at \
         `spacing` along `direction` (`x` unless `y`), which makes `manual` systems real too; its old `auto/` members that the rule no \
         longer lays are removed and hand-placed ones stay. `members` lists members already made. Returns the system's `id`, `guid`, \
         `name`, `kind`, `host`, `path`, `at`, `envelope`, `outline`, `holes`, `rule`, `members` and, with `generate`, `generated` \
         (`created`, `updated`, `removed`, `warnings`)",
        framing_system,
    ),
    edit(
        "framing_members",
        ui_msg!("Framing Members"),
        &[],
        "{system?, host?, members: [{key, role, start, end, width, depth, plies?, plies_axis?, width_axis, depth_axis, material?, \
         density?, params?}, …], prune?: true} framing members made or changed by their keys, all in one undo step, up to 5000. Each \
         spec's `key` is unique within its system (or, with no system, within its manual group of the same host), and a member found \
         by key keeps its id and GUID while its geometry, section, role and material change; one not found is made. `system` names a \
         framing system, and the members join it; `host` names a wall, floor or roof (a system's own unless given); with neither, the \
         members are free. `prune` (only with `system`) removes the system's members whose keys aren't in the list. Returns `system`, \
         and the `created`, `updated` and `removed` counts, with `members` as {key, id, guid}",
        framing_members,
    ),
    edit(
        "unframe",
        ui_msg!("Remove Framing"),
        &[],
        "{ids | id} walls (their types: every wall of each), floors and roofs framed no more: their framing type is left in the project",
        crate::framing::unframe,
    )
    .menu("Structure > Framing"),
    other(
        "framing",
        ui_msg!("Framing Members"),
        "{id} a framed wall's, floor's or roof's members and cut list, read and never built: {host, type, layer (the structure \
         layer's GUID), material, origin [x, y] (a wall's start; a floor's outline's first corner; a roof's first slope's), \
         x_axis (along the wall; the way the floor's joists run; up the roof's first slope), depth_axis (to its left), \
         members: [{key, role (bottom_plate, top_plate, stud, king, jack, cripple, header, sill, blocking; joist, rim, trimmer; \
         rafter, ridge), section [thickness, depth] of one ply as sawn (a rafter's depth square to its slope), plies, grain \
         (up, along or across: the way its length runs), length (the cut length: up an upright's longest edge, along a lying \
         one's slope, across one lying across), stock (the shortest stock length it's cut from; null, longer than all of \
         them), s [from, to] along x_axis from origin, across [from, to] to its left, z [bottom at s from, bottom at s to, top \
         at s from, top at s to], absolute, frame? {origin, x_axis} (a member not square to its host's frame, a rim along a \
         floor's skewed edge, every member of a roof in its slope's frame, up the slope: its s and across are in this frame)}], \
         cut_list: [{role, section, plies, length (to the mm), stock, count}], warnings; a wall's also edits (its members \
         edited by hand, `framing_member`: [{key, section?, plies?, excluded?}], laid over the members, which leave out the \
         excluded); a floor's and a roof's also supports \
         (the ids of the beams and walls bearing its joists or rafters) and span (the longest clear span of one between them, \
         in plan, mm); a floor's angle (the way its joists run, degrees); a roof's faces [{index, origin, x_axis, slope \
         (degrees)}], its slopes as framed}. Keys stay while what \
         they belong to does: a wall's grid studs `stud/<station>` (counted from the layout's origin), end studs `stud/start` \
         and `stud/end`, `corner/start`, `tee/<wall GUID>/0`, an opening's `<GUID>/king/left/0`, `<GUID>/header`, \
         `<GUID>/cripple/top/<station>`, plates `bottom_plate/<ply>/<start or the door GUID it follows>/<piece>` and \
         `top_plate/<ply>/<piece>` (ply 0 the lowest bottom plate, the highest top plate; one spliced at a stock length adds \
         `/<n>`, its pieces from 0), `blocking/<row>/<key of the stud it starts at>`, an opening's flats where a cripple would \
         be too short `<GUID>/blocking/top/<i>` and `<GUID>/blocking/bottom/<i>`; a floor's grid joists `joist/<station>/<piece>` (stations counted across from the layout's origin: \
         `start` the outline's least across, `end` its most), edge joists `edge/<edge index>/<piece>`, rims `rim/<edge \
         index>`, an opening's `opening/<index or shaft GUID>/trimmer/<left or right>/<ply>/<piece>` and \
         `opening/<…>/header/<start or end>/<ply>`, a pair under a wall `under/<wall GUID>/<0 or 1>/<piece>`, blocking \
         `blocking/<key of the line on its right, at less across>/<row>`; a roof's are a floor's under `face/<slope>/` (`rafter` \
         for `joist`: `face/0/rafter/<station>/<piece>`, `face/0/edge/<edge>/<piece>`, `face/0/rim/<edge>`), a ridge board \
         `face/<lower slope>/ridge/<edge>` (a rim or a ridge board spliced at a stock length adds `/<n>`); slopes are numbered as the roof's faces are, so an edit to its footprint that \
         changes how they meet may number them anew",
        crate::framing::query,
    ),
    edit(
        "framing_member",
        ui_msg!("Framing Member"),
        &[],
        "{id, key | keys, section?, plies?, exclude?, reset?} a framed wall's members edited one by one (`framing` lists their \
         keys): `section` [thickness, depth] mm gives one ply another size and `plies` another number of plies; `exclude: true` \
         leaves the member out, `exclude: false` takes it back; `reset: true` drops its edits. A member keeps its place: an \
         upright one stays centred where it stood, along the wall and across it; a lying one stays centred across the wall, on \
         what it lies on (a top plate and a sill under what they lie under); nothing round it moves, and one that comes out \
         deeper than the structure layer or runs into another member is warned of. Each edit is kept with the wall by the \
         member's key and laid over the members whenever they're worked out, so the 3D view, plans, sections, the schedule, \
         the cut list and IFC take it; one whose member goes (a window moved away, the studs laid out again) sleeps until it \
         comes back. Replies with the members as `framing` gives them, the wall's `edits` and its `warnings`",
        crate::framing::edit::command,
    ),
    other(
        "timber_framing",
        ui_msg!("Timber Wall Framing"),
        "{wall, layer, window, spacing, thickness, depth, header_height} read the framing members and clear bays of a straight isolated wall. \
         Select its structural layer and one rectangular window by id or GUID. Supply lengths in mm. Dimensions are measured from the interior layer face. \
         Each xz rectangle [left,right,bottom,top] spans the layer depth. Keys are local to the returned wall and layer GUIDs.",
        crate::timber::query,
    ),
    other(
        "inspect",
        ui_msg!("Inspect"),
        "{brief?} levels, element counts, types, warnings and undo history; with `brief` the library is its size only \
         (`library`), not its types, materials, families, parameters and images, which is most of the answer",
        inspect,
    ),
    other_files(
        "render",
        ui_msg!("Render"),
        "{family?, type?, mode?: 3d|plan|elevation, wall_thickness?, view?: a level's, section's or elevation's name or id, a sheet's \
         number, or {3D}, ceiling?, width?, height?, path?, \
         azimuth?, elevation?, eye_elevation?} a family on its own with `family` — its `type` (the first by default) standing in a \
         model of its own, in a wall `wall_thickness` mm thick (200) if it's a door's or a window's, nothing of this project's \
         touched or left behind: `3d` (as seen from the south-east), `plan` (what its symbols draw) or `elevation` (front-on, \
         as seen from the north), a PNG as `pngBase64` or at `path`. Without it: a level's floor plan (with `ceiling`, its \
         reflected ceiling plan, looking up from 2300 mm), a section, an elevation, a sheet (at 5 px a paper mm), or the 3D view seen from \
         `azimuth` degrees round from east (counter-clockwise) and `elevation` degrees up (by default from the south-east, \
         30° up), fitted; in perspective (see `perspective`) through its lens, and with `eye_elevation` from an eye that high \
         (mm) looking at the same point, as a PNG (pngBase64), or written to a path: .png, .svg for a plan, .pdf for a sheet. A plan, section, \
         elevation or sheet that could not draw something as asked (a fill pattern too dense for the view, more ink behind \
         a region than is kept above it, or unsupported drawing lettering replaced with a question mark) says so in the reply's `notes`",
        render_view,
        Files::Conditional,
    ),
    edit_files(
        "schedule",
        ui_msg!("Schedule"),
        &[],
        "{name?, category?, categories?, fields?, filters?, sort?, grouped?, template?, host?, level?, show?, path?} a schedule view, as Revit's View > Schedules makes one, \
         and its table: columns, rows, the `elements` each row lists, and totals (and a .csv file with a path, or an .xlsx workbook for a path ending .xlsx). A new one needs `name` and `category`: rooms, \
         doors, windows, walls, floors, ceilings, roofs, columns, structural columns, footings, beams, strip footings, components, \
         stairs, ramps, railings, levels or sheets; `structuralframing`, a row for each framing member a plugin materialized \
         (`framing_members`), with Host, Host Type, System, Role, Section, Length, Volume, Mass, Key, Level and Count; `framingmembers`, a row for each member of every framed wall (Host, Host Type, \
         Framing Rule, Role, Section as `38 x 89` or `2 x 38 x 184`, Length cut to the mm, Stock Length, 0 when spliced; Level, \
         Key, Count; grouped by Role, Section and Length it is the cut list); or `multicategory`, as Revit's Multi-Category \
         Schedule: a row for each element of \
         `categories` ([\"walls\", \"doors\"…]; none, every built one but rooms, levels, masses and sheets), with the fields they share \
         (Category, Family, Type, Level, Count, Width, Height, Length, Thickness, Area: a wall's length by its height, a door's \
         width by its height; Material: its type's structure layer's, a run's type's, a family's), each empty where its \
         category has none; `category` \
         alone reads its own (Room Schedule, Door Schedule, Window Schedule, Wall Schedule, Floor Schedule, Level Schedule, \
         Sheet List, each the project's once changed). `fields`: its columns, in order, each a field's name (`available` lists them: its \
         category's own, Count, project parameters, a component's family's parameters) or {name, formula?, kind?: \
         number|length|area|yesno, heading?, total?}; with a formula, a calculated field worked out from the row's other \
         fields as a family's formulas are (lengths in mm, areas in m²; `Area * 120`); `total` sums it in a totals row. \
         `filters`: [{field, op: equals|not-equals|greater|greater-or-equal|less|less-or-equal|contains|not-contains|\
         begins-with|not-begins-with|ends-with|not-ends-with|has-value|has-no-value, value}, …], the elements all of them \
         keep (text in any case, numbers as the schedule shows them, an unset yes or no as no). `sort`: [field or {field, descending?}, …], in turn (its first column unless it says; Phase Created \
         and Phase Demolished in the project's order of phases, a phase never demolished after the last); \
         `grouped`, a row for each set of the sort fields' values: Count and totals summed, and a field whose values differ \
         left empty. Each one given replaces the last; `fields: []` goes back to its category's. `template` \"steel_list\" (the bars by host and \
         mark, with shape, count, length, total length and weight) or \"steel_summary\" (by level, grade and diameter) makes a schedule of \
         the project's bars, grouped, named in the project's language (`name` says otherwise): `host` (an element's id) and `level` (a name \
         or id) keep one host's or one level's bars, and put the host's id or the level's name in the default name; `show` is \
         `count`, `weight` or `both` (both) and takes the weight or the count column out; `fields`, `filters`, `sort` and `grouped` \
         given with it replace the template's. `template` \"materials_summary\" (`level` a level's name or id) makes a \
         schedule of beams, columns, structural columns, footings, strip footings and floors, by level and category, with their count, \
         volume, formwork area and rebar weight, each totalled, as `quantities` works them out; it cannot split by a project parameter, \
         which `quantities` with `by` does",
        schedule,
        Files::Write,
    ),
    edit(
        "graphics",
        ui_msg!("Visibility/Graphics"),
        &[],
        "{view?: a level's, section's or elevation's name or id, or {3D} (the lowest level's plan unless given), hide?: [category, \
         …], show?: […], hide_elements?: [id, …], show_elements?: […], categories?: {category: override | null, …}, elements?: \
         {id: override | null, …}, filters?: [{filter, hidden?, projection?, cut?, halftone?, transparency?}, …], phase?: name \
         | null, phase_filter?: name | null, options?: {set: option | null, …}, layers?: {drawing: [layer, …] | null, …}, template?: name | null, \
         background_grid?: {visible?, main?: {enabled?, color?: [r,g,b], pen?: 0..16}, sub?: {enabled?, color?, pen?}, \
         spacing?: [X,Y] (mm), divisions?: [X,Y] (1..1000), rotation?: degrees (-360..360)} | null, \
         orientation?: project_north|true_north (a plan's: which north is up; true north turns it on screen by the active \
         location's angle to true north, never the model), reset?: true} what a view hides and how it draws the rest, as Revit's Visibility/Graphics does; with \
         none of those, the view's settings as they are. A category hidden (walls, floors, rooms, grids, dimensions, levels…, \
         in any case, singular or plural) leaves all its elements out of that view, and `hide_elements` the elements given. \
         In a 3D view rooms are hidden unless shown (`show: [rooms]`), every new 3D view so; shown, each is a \
         see-through solid. Subcategories are hidden and shown as categories are, and go with their category: under rooms, `roomreference` (the \
         cross at each room's point, hidden unless shown, as Revit's Rooms > Reference) and `roomseparator` (room separation \
         lines); under doors and windows, `dooropening` and `windowopening` (a door's swing, a window's opening lines: the \
         family symbols that name the subcategory `Opening`); under walls, `framing` (a framed wall's studs, plates and \
         headers: hidden, its structure layer is drawn whole, as an unframed wall's) and `wallstructure`, `wallsubstrate`, \
         `wallthermal`, `wallmembrane`, `wallfinish` (a compound wall's layers of that function: hidden, plans, sections, \
         elevations and 3D draw the wall as its other layers); under floors, `floorframing` (a framed \
         floor's joists, rims and trimmers in 3D and sections: hidden, its structure layer is drawn whole) and \
         `floorframingline` (their outlines in a plan: shown unless the view hides them); under \
         roofs, `roofframing` (a framed roof's rafters, ridge boards, rims, trimmers, headers and \
         blocking in 3D and sections: hidden, its structure layer is drawn whole) and `roofframingline` (their outlines, \
         in a plan of the roof's level: shown unless the view hides them). An \
         override is {hidden?, projection?: style, cut?: style, halftone?, transparency?}, a style {color?, weight? (a pen, \
         0 to 16: 0 a hairline, the thinnest line the screen or printer draws at any scale; 1 to 16 widths on paper from 0.10 to \
         4 mm, 4 being 0.18 mm and 10 0.35 mm, a cut wall's outline), dash? (solid, dashed, dotted), fill?, foreground?, background?, no_fill?}, a colour [r, g, b] or \"#rrggbb\". \
         Foreground and background override independent pattern layers: {pattern: a fill pattern's name | null, color?: [r,g,b]}; \
         a null pattern hides that layer; a null foreground or background restores inheritance. They draw in plans, ceiling \
         plans, section cuts and filled regions, using drafting patterns at paper scale and model patterns at model size. \
         `no_fill: true` leaves model surfaces outline-only in plans and ceiling plans, independently for cut and projection; \
         false restores paint and null inherits. It does not affect sections or 3D. \
         Projection is what a plan sees below its cut plane, a section beyond its line and the annotation; cut is what the view \
         cuts; `fill` is the cut's poché, or a 3D view's surface; in a 3D view, and in what a section sees beyond its line, a \
         projection's `color` is the colour of the edges (weight and dash draw lines, and those are vectors). Halftone draws it \
         halfway to the paper; transparency (percent) sees through it in a 3D view. Halftone and transparency only add: a \
         filter or an element can lighten what its category doesn't, not take its category's away. Overrides merge into the last (null takes a field or the override away); an element's own \
         beats the filters applied (the first prevailing), which beat the category's. `filters` replaces the list applied; \
         `template` follows a view template; `reset` takes away all of the view's own settings. `phase` is the phase the view \
         shows (the project's last unless it says) and `phase_filter` how it shows each status of what's in it (see `phase`); \
         `options` chooses the design option it shows of a set (the set's primary unless it says; see `option`); `layers` the \
         layers of each CAD drawing it hides, by the drawing's name (null shows them all again)",
        view_graphics,
    ),
    edit(
        "section_box",
        ui_msg!("Section Box"),
        &[],
        "{view?: a 3D view's name or id ({3D} unless given), on?: true | false (true unless given), min?: [x, y, z], max?: \
         [x, y, z]} the box a 3D view is cut to, as Revit's Section Box: six planes square to the axes, keeping what lies \
         between `min` and `max` (mm; each at least 10 mm past the other on every axis), the model's surfaces and its point \
         clouds alike, so a scan's floors and ceilings can be cut away to show its walls. What it cuts away isn't drawn or \
         picked. A corner not given stays where it was; turned on with none, it's fitted round the model, 300 mm clear of \
         it. `on: false` turns it off and keeps its extents for when it's turned on again",
        section_box,
    ),
    edit(
        "perspective",
        ui_msg!("Perspective"),
        &[],
        "{view?: a 3D view's name or id ({3D} unless given), on?: true | false (true unless given), lens?: mm} a 3D view seen \
         in perspective, as through a camera, or with `on: false` parallel (axonometric) again, as the ViewCube's Toggle to \
         Perspective and Toggle to Parallel do. `lens` is the focal length it is seen through, 10 to 600 mm on a 35 mm camera \
         (whose 36 mm of film is the picture's width): 35 unless given or set before; turned off, it keeps it. The eye stands \
         back from the middle of the picture as far as the lens and the zoom say; `render` takes how high it stands",
        perspective,
    ),
    edit(
        "graphic_display_options",
        ui_msg!("Graphic Display Options"),
        &["GD"],
        "{view?: a 3D view's name or id ({3D} unless given), edges?: true | false, silhouette?: px, ambient_shadows?: true | \
         false} how a 3D view draws its edges and shadows, as Revit's Graphic Display Options: `edges`, the lines where its \
         surfaces meet in Shaded (on unless turned off; Hidden Line always draws them); `silhouette`, an outline that many \
         pixels wide (a whole number, 0 to 10; 0, the default, for none) round what stands in front of what is further off \
         or of nothing; `ambient_shadows`, soft shadows where faces meet inside a corner (off unless turned on). What is left \
         out stays as it was; with none of them it only says what the view has",
        graphic_display_options,
    ),
    edit_files(
        "background",
        ui_msg!("Background"),
        &[],
        "{view?: a 3D view's name or id ({3D} unless given), kind?: none | solid | two_color | gradient | image, color?, top?, \
         bottom?, stops?: [[percent, colour], …], path? | picture?, fit?: fill | fit | stretch, ground?: colour | false} what a \
         3D view shows where the model doesn't, as Revit's Graphic Display Options > Background. Colours are \"#rrggbb\" or \
         [r, g, b]. `kind` fills it: `none`, the canvas's paper; `solid`, one `color`; `two_color`, `top` over the picture's \
         middle and `bottom` under it; `gradient`, blended down the view through `stops`, each a colour at a percent from 0 \
         (the top) to 100 (the bottom), 1 to 16 of them in any order; `image`, a PNG or JPEG file (`path`, taken into the \
         project as `image` takes one) or a picture the project holds (`picture`, its id from `assets`), filling the view \
         (`fill`, cut to its shape, the default), whole within it (`fit`) or stretched over it (`stretch`). `ground` turns the \
         horizon on: everything the view shows at elevation 0 and below is that colour, its edge following the camera as it \
         turns (in perspective the eye's level, far off; in a parallel view as if seen through the default lens, so from \
         the top the ground fills it); `false` turns it off. What is left out stays as it was, a colour not had yet a sky's or a ground's. With \
         neither `kind` nor `ground` it only says what the view has. Returns {view, background}",
        background,
        Files::Read,
    ),
    edit(
        "camera",
        ui_msg!("Camera"),
        &[],
        "{eye?: [x, y, z], target?: [x, y, z], lens?: mm, view?: a 3D view's name or id, name?} a 3D camera as Revit's \
         Camera tool makes one: with `eye` (where the camera stands, mm) and `target` (what it looks at, mm) it makes a new \
         named perspective 3D view looking from `eye` at `target` through `lens` (35 mm unless given, 10 to 600), named \
         `name` or by number (\"Camera 1\", \"Camera 2\"…). With `view` too, it gives that 3D view the camera instead (its \
         id stays; `{3D}` may be given one): a point left out stays as that camera has it, so `lens` alone or one point \
         alone changes just that, and a view without a camera yet needs both. With `view` and none of `eye`, `target` or \
         `lens` it reads the camera back: `eye`, `target`, `lens` and whether the view is in perspective (null eye/target \
         for a view with no camera yet). The eye is never on the target, so the view always has a direction to look in",
        camera,
    ),
    edit(
        "work_plane",
        ui_msg!("Work Plane"),
        &[],
        "{view?: a 3D view's name or id ({3D} unless given), level?: a level's name or id, points?: [[x, y, z], [x, y, z], \
         [x, y, z]], surface?: {point: [x, y, z], normal: [x, y, z]}, offset?: mm} what a 3D view sketches on, as Revit's \
         Work Plane > Set: a level; the plane through three `points` (not along a line), facing up unless upright; or a \
         surface of the model, a point of it and the way it faces (a wall's face, picked). Any of them may be moved `offset` mm \
         along its normal (up, for a level; 0 unless given), and may lie at any angle, upright too: what a tool may sketch on \
         it is up to the tool (a floor, a ceiling, a roof and a shaft need a level plane, and stand on the highest level at or \
         below it). Given only `offset`, the plane as it is is moved by that instead. Given nothing, it's the lowest level \
         again, as it is until set. A level deleted takes its work plane with it. As the Work Plane dialog's Name: `name` \
         (`Level : Level 2`, `Reference Plane : Ramp`, or a level's or a named reference plane's own name), or `ref_plane` (a \
         reference plane of the project by name, id or GUID): on a reference plane the work plane follows it, moved and turned \
         with it; `dissociate: true` leaves it where the plane is now and no longer following (as does deleting the plane). \
         Says the plane: its `name` as the dialog's Current Work Plane says it, its `level` or `ref_plane` (ids), a point of \
         it (`origin`), its `normal`, its height at the origin where it isn't upright (`z`) and its `slope` in degrees from level",
        work_plane,
    ),
    edit(
        "filter",
        ui_msg!("View Filter"),
        &[],
        "{name, categories?: [category, …], rules?: [{field, op, value}, …], delete?: true} a view filter, as Revit's parameter \
         filters are: the elements of its categories (any a schedule can be of: walls, doors, rooms, components…) that hold \
         every rule, a schedule filter's (`field` of the category, `op`: equals, not-equals, greater, greater-or-equal, less, \
         less-or-equal, contains, not-contains, begins-with, not-begins-with, ends-with, not-ends-with, has-value, \
         has-no-value; `value`), and every element of them without rules. A view applies it with `graphics {filters}`, \
         hiding what it picks out or drawing it another way. Gone, views stop applying it. Replies with the filter and the ids \
         it picks out; `name` alone reads one",
        view_filter,
    ),
    edit(
        "template",
        ui_msg!("View Template"),
        &[],
        "{name, from?: a level's, section's, elevation's or 3D view's name or id, like?: another template's name, \
         kind?: plan | section | 3d | null, rename?, controls?: [categories, filters, range, \
         phase, options, scale, detail, style, background_grid], view_range?: {top?, cut?, bottom?, depth?, top_from?, bottom_from?, depth_from?}, phase?, phase_filter?, options?, \
         scale?: 1 | … | 100000, detail?: coarse | medium | fine, visual_style?: shaded | hidden_line | wireframe, \
         background_grid?: grid settings as in graphics, hide?, show?, categories?, filters?, reset?, delete?: true} a view template, as Revit's: settings under a name for \
         views to follow with `graphics {template}`. `kind` is the views it is for (plans, elevations and sections, or 3D \
         views; null, any), which `from` sets; `like` makes a new one a copy of another (Duplicate); `rename` names it anew, \
         and its views follow it under that name. `from` takes a view's categories (hidden and overridden), filters and, a \
         plan's, view range, its phase and phase filter, its design options, its scale, detail level and visual style; \
         `controls` is what views following it get from it (all nine unless it says) and cannot change for themselves: its \
         categories, its filters, a plan's view range, its phase with its phase filter, its design options, its scale (`scale` \
         command), its detail level (`detail`), its visual style (`visual_style`). `hide`, `show`, `categories`, `filters`, \
         `phase`, `phase_filter`, `options`, `scale`, `detail`, `visual_style`, `background_grid` and `reset` change it as they change a view; \
         `view_range` merges into its range, its planes measured from the level of each plan that follows it (associated, \
         above, below or unlimited; never a level named, as `modify` may give a plan's). Changed, every view following it follows. Gone, they keep their own settings. \
         `name` alone reads one",
        view_template,
    ),
    edit(
        "phase",
        ui_msg!("Phasing"),
        &[],
        "{name?, before?, after?, rename?, delete?, into?, now?, overrides?} the project's phases, in order, as Revit's \
         Phasing does: a project starts with Existing and New Construction. `name` alone adds a phase at the end (or `before` \
         or `after` another); with `rename`, renames it (its elements, views and templates follow); with `delete`, takes it \
         out, its elements made and taken down in `into` instead (needed while anything holds it). An element is made in a \
         phase (its `Phase Created` parameter, the first unless it says) and may be taken down in a later one (`Phase \
         Demolished`), set with `modify {params}`; `now` (a phase, or null) is the phase what this session's commands make \
         is made in (the first phase leaves no value), and nothing they make comes down (see `renovation`). A view shows a phase and a phase filter (`graphics {phase, \
         phase_filter}`): what's made after it isn't there, what's taken down before it neither, and the rest is new (made in \
         it), existing, demolished (taken down in it) or temporary (both), each shown as its phase filter says (see \
         `phase_filter`). `overrides` ({new|existing|demolished|temporary: override | null}, merged: an override as \
         `graphics` has it, without hidden) is how a phase filter draws what it says overridden; the first two statuses \
         start halftone and dashed red. Replies with the phases, `now` and the overrides",
        view_phases,
    )
    .menu("Manage > Phasing"),
    edit(
        "renovation",
        ui_msg!("Renovation"),
        &[],
        "{status?, ids?, phase?} the status of the work, as a renovation palette sets it, over the project's phases: `phase` \
         is the work's (the project's last unless it says; a view's), the one before it what stands. `status` (existing, \
         demolished or new) alone is what this session's commands make from now on: existing is made in the phase before, \
         demolished made there and taken down in `phase`, new made in `phase`; null follows the view again (no phase of the \
         session's own, as `phase {now: null}`). With `ids` it gives those elements that status instead, in one undo step, a \
         door or window a phase of its own; existing and demolished keep an earlier phase an element was made in. `ids` alone \
         reads them. Refused in a project of one phase. Replies with the session's `status` in `phase` (null when it follows \
         the view), `now` and `demolish` (its phases), `existing_phase` and `new_phase`, and with `ids` each one's `status` \
         (new, existing, demolished, temporary, or null where it isn't in `phase`) in `elements`, and `selection`: theirs \
         when they share it, else mixed",
        renovation,
    )
    .menu("Manage > Phasing"),
    edit(
        "phase_filter",
        ui_msg!("Phase Filter"),
        &[],
        "{name, new?, existing?, demolished?, temporary?, delete?} a phase filter: how a view shows each status of what's in \
         its phase, each `by-category` (as its category and the view's overrides say), `overridden` (as the project's \
         overrides for that status say) or `not-displayed`. A project has Show All, Show Complete, Show New, Show Previous + \
         Demolished and Show Previous + New; any may change. A new one starts by category throughout. One in use by a view or a \
         template can't be deleted. Replies with the filter",
        view_phase_filter,
    )
    .menu("Manage > Phasing"),
    edit(
        "option",
        ui_msg!("Design Options"),
        &[],
        "{set?, options?, primary?, option?, rename?, delete?, accept?, now?} sets of design options, as Revit's Design \
         Options has them: `set` with `options` ([names]; no colons) makes a set or changes its options (one with elements in \
         it stays), `primary` is the option a view shows unless it chooses (the first by default). An element is in an option \
         by its `Design Option` parameter, `set: option`, set with `modify {params}` (a door or window with none is in its wall's); \
         it shows only in a view that shows that option: `graphics {options: {set: option | null}}`. `now` (`set: option`, or \
         null) is the option what this session's commands make is made in. `rename` renames the set, or with `option`, one of \
         its options (elements and views follow). `accept` keeps the primary option's elements in the model and deletes the \
         others' (and the set); `delete` deletes the set and every element in its options. Replies with the set (`deleted` \
         lists the elements that went)",
        design_options,
    )
    .menu("Manage > Design Options"),
    Command {
        id: "measure",
        label: ui_msg!("Measure"),
        aliases: &["ME"],
        params: "{from: [x, y], to: [x, y]} what a ruler laid between two points reads (mm): its `length`, its parts `dx` and `dy`, \
                 and its `angle` in degrees from east, counter-clockwise; it changes nothing",
        run: measure,
        undoable: false,
        menu: None,
        files: Files::None,
    },
    edit(
        "circuit",
        ui_msg!("Circuit"),
        &[],
        concat!(
            "Two commands in one id. (1) A circuit of the model: {devices: [ids], panel: id, name?, number?, rating?, poles?, voltage?, \
             classification?, demand_factor?, wires?} makes one: the devices (components of a family with a power connector, each in one \
             circuit) on a distribution board, behind a breaker of `rating` amperes (a standard one for the load unless given) and `poles` \
             (the devices'), at the `voltage` its board's system supplies (a voltage of the project; unset, the system's line-to-neutral \
             for one pole, line-to-line for more), `number` on the board (the next free unless given), `classification` (its devices'), \
             `demand_factor` (above 0 up to 1, 1) and `wires` {hot: {wire_type, section}, neutral?, ground?} (sections of the wire type's \
             table, in mm²). {id, ...} changes one, merging fields; {id, add?: [ids], remove?: [ids]} its devices; {id, delete: true} \
             takes it away; {list: true} or {panel: id} lists the circuits, all or a board's, each with its devices, installed and \
             demand VA, current and the load of each pole. A device draws at its connector's voltage, within the band of the circuit's \
             voltage, on as many poles as the circuit has, and a refusal names both voltages. Circuits are not copied. (2) The sizing: ",
            "{load, apparent?, demand?, power_factor?, phases?: FN|FF|3F|3FN, system?: 127/220|220/380|230/400, use?: lighting|power, length?, \
         method?, insulation?: pvc|epr, conductor?: flexible|rigid, ambient?, grouped?, bundle?, spacing?, soil?, section?, breaker?, \
         drop_limit?, reduced_neutral?} one electrical circuit sized as NBR 5410:2004 asks, for copper: `load` in W (or VA with \
         `apparent`), `demand` (0 to 1, 1) and `power_factor` (over 0 to 1, 1; a first value, not a claim about the load), `phases` \
         (FN one phase and neutral, the default; FF; 3F; 3FN balanced), the voltage `system` (127/220), `use` (power: 2.5 mm² at least; \
         lighting 1.5), `length` to the farthest load (mm; none: no drop is checked), the installation `method` of Tabela 33 (7: a \
         conduit in masonry; also 1 to 8, 11, 11A, 61, 61A), `insulation` (pvc 70 °C, or epr 90 °C), `conductor` (flexible, the larger \
         resistance; or rigid), `ambient` °C (30 in air, 20 in soil), `grouped` circuits in the conduit (this one included), `bundle` \
         (method 11 cables bundled), `spacing` between buried conduits (mm) and `soil` resistivity (K·m/W), and a `section` (mm²) and \
         `breaker` (A) already chosen, which are never made smaller. Replies with the design current, the section and breaker that give \
         I_B ≤ I_n ≤ I_Z (which gives I_2 = 1.45 I_n ≤ 1.45 I_Z for the breakers of NBR NM 60898) with the drop within `drop_limit` (4 %), the current the section carries, the drop, \
         the conductors (phases, neutral, protective), the factors, and what the chosen section and breaker give. It changes nothing; \
         aluminium, trays, several layers, short circuit and harmonics are not checked. It has no shortcut: Revit has no tool for it",
        ),
        circuit,
    ),
    other(
        "conduit_fill",
        ui_msg!("Conduit Fill"),
        "{section, phases?: FN|FF|3F|3FN, circuits?, reduced_neutral?, family?, size?} the fill of a conduit as NBR 5410 asks, for the \
         conductors of a circuit (its phases, neutral and protective conductor, of `section` mm²) times `circuits` in the same conduit \
         (1): their cross-sections by outside diameter over the conduit's inside, at most 53 % for one cable, 31 % for two, 40 % for \
         three or more. `family` (pvc-thread, pvc-solder, steel-heavy, steel-rir; pvc-thread) and `size` (its mark, e.g. 3/4\"; none: \
         the smallest that fits). The dimensions are the makers' own from their catalogues, each family naming maker, document, page \
         and address; the inside diameter is the outside less twice the wall. The data covers the flexible 750 V PVC cable of 0.5 to \
         240 mm² only: there is no `insulation` key, and a section above 240 mm² is `pending`, never guessed. `sections_mm2` lists the \
         conductors of one circuit (`circuits` of them are in the conduit). Cable trays are not sized. It has no shortcut: Revit has no \
         tool for it. It changes nothing",
        conduit_fill,
    ),
    other(
        "drain_size",
        ui_msg!("Size a Sanitary Drain"),
        "{units?, fixtures?: {wc?, lav?, sink?, shower?, laundry?}, role?: branch|main|stack, slope?, floors?, min_dn?} the DN of a \
         sanitary drain as NBR 8160 asks, by the fixture units (UHC) it carries: `units`, or `fixtures` counted (Tabela 3: a water \
         closet 6 UHC and DN 100, a lavatory 1 and 40, a sink 3 and 50, a shower 2 and 40, a laundry tub 3 and 40; the drain is never \
         smaller than the fixtures' own). `role`: a `branch` (ramal de esgoto, Tabela 5, the default), a `main` (subcoletor or coletor \
         predial, Tabela 7 by `slope`, a fraction, 0.01 by default; DN 100 at least) or a `stack` (tubo de queda, Tabela 6 by the \
         building's `floors`, up to three or more). `min_dn` is the largest drain flowing into it. Replies with the `dn`, what it \
         carries (`capacity`) and the `minimum_dn` the fixtures ask. A blank in the standard's table means not allowed: DN 100 and 150 \
         carry nothing in a building drain at 0.5 %, and a branch or a building drain never borrows the other's table. For a `main` \
         every fixture given counts, where item 5.1.4.2 counts only the largest fixture of each bathroom in a residential building: pass `units` already \
         reduced to follow it. It has no shortcut: Revit has no tool for it. It changes nothing",
        drain_size,
    ),
    other(
        "vent_size",
        ui_msg!("Size a Sanitary Vent"),
        "{units, wc?, stack_dn?, length?, trap_dn?} the DN of a sanitary vent as NBR 8160 asks, by the units (UHC) of what it vents: a \
         branch vent (ramal de ventilação, Tabela 8; `wc` says a water closet is in the group), or, with `stack_dn` (the DN of the \
         stack or drain served) and `length` (mm, from its foot to its open end), a vent stack or header (Tabela 2). `trap_dn` adds the \
         longest run from a trap of that DN to its vent (Tabela 1). It has no shortcut: Revit has no tool for it. It changes nothing",
        vent_size,
    ),
    other(
        "hydrant_size",
        ui_msg!("Size Hydrants"),
        "{column?: 1-5, area?, type?: 1|2|3|4-40|4-65|5, hydrants?, inside?, nominal?, material?: steel|steel-wet|copper|pvc|pex, length?, rise?} \
         hydrants and hose reels as IT 22/2025 of the CBPMESP asks. With `column` (of Tabela 3, by the occupation) and `area` (m², \
         built) it replies the system type and the fire reserve (m³). With `type` (Tabela 2; 4 comes as 4-40 or 4-65 by its nozzle) \
         it replies the design flow, that of the two most unfavourable jets (`hydrants`, 2 by default), and the head at the nozzle; \
         with `inside` (mm) it also replies the speed (5 m/s at most), the Hazen-Williams head loss over `length` (m) of the \
         `material` (Tabela 1: `steel` is black steel in a dry system, C 100, the lowest steel row and the default, `steel-wet` is galvanised or wet, C 120), the head needed at the start of the pipe with its `rise` (mm, up) and, with `nominal` (mm), whether \
         the pipe is big enough (DN 65; DN 50 for types 1 and 2). `length` and `rise` are in millimetres. `need_mca` is the nozzle \
         head + the head loss of the straight pipe + the rise: it leaves out the hose, the fittings and the pressure at the source \
         (`need_covers` says so), and `ok` is only the nozzle head within 100 mca, the speed and the pipe's size (`ok_covers`), not \
         a verdict on the design. A `type` that contradicts `column` and `area` is an error. Notes 1 and 2 of Tabela 3 (a system one type lower in some cases) are not applied. `region` is SP, the only one: this is the \
         São Paulo rule, and no other state's. It has no shortcut: Revit has no tool for it. It changes nothing",
        hydrant_size,
    ),
    other(
        "network",
        ui_msg!("Pipe Network"),
        "{system?, level?, tolerance?} the pipe network, worked out from the model and never stored: where pipes' ends and the \
         pipe connectors of fixtures, fittings and valves meet. Points within `tolerance` mm (1 by default, 50 at most) are one node; a \
         pipe's end or a connector on another pipe's length is a node too, splitting that pipe into two edges (the element stays \
         whole); a fitting's or a valve's connectors are joined through it, a fixture's are not (its waste and its water are \
         networks of their own). `system` keeps the networks that pipe system's pipes are in; `level` (a name, id or GUID) only \
         that level's pipes and components. It replies `nodes` (`at`, what meets there: a pipe's `start` or `end`, a pipe `along` \
         which it lies, a component's `connector` and its `domain`), `edges` (a pipe's piece and its `length`, or `through` a \
         fitting), `groups` (the elements joined together, their pipes' systems and their connectors' domains), `open` (ends and \
         connectors that meet nothing, as Revit's Show Disconnects marks) and `warnings`, which never refuse the model: \
         `systems_meet` (pipes of two systems in one network), `domains_meet` (connectors of two domains, waste and cold water), \
         `joined_mid_run` (a pipe met along its length, with no fitting) and `smaller_downstream` (in a network with a waste \
         connector, a pipe leaving a node downhill narrower than one coming down to it). It has no shortcut: Revit has no tool for it. \
         It changes nothing",
        network,
    ),
    other(
        "load_points",
        ui_msg!("Residential Load Points"),
        "{rooms?: [{name, area, perimeter, kind?: bath|kitchen|service|dry|veranda|other, points?}], alternative?, standard?} the lighting \
         and the general-use outlets (TUG) of a dwelling's rooms as NBR 5410:2004 item 9.5.2 asks. The numbers are the \
         project's electrical code's `load_points` section (Manage > Building Codes, NBR 5410 in BIMCraft's codes; every row naming \
         its source), as the project or an amendment changed them; `standard` names a set of BIMCraft's instead, and the answer gives `standard`, `standard_source`, `lighting_source` and \
         each room's `source`. The rooms are `rooms` (`area` in m², \
         `perimeter` in millimetres, `points` the outlets the room has, the least it needs when absent) or, without it, the rooms of the \
         model, measured inside the walls' finish, with the power outlets and the luminaires that stand in each (the room a \
         component's point is in, at the walls' centre lines; standing in the last phase, primary design options): `tug_points` and \
         `lighting_points` are those drawn, and a room with no luminaire is not `ok`. Where the model draws no outlet, or no \
         luminaire, at all, that count is the least instead (`counted` says which were drawn). A room's kind is known by its name (Portuguese or English: banheiro, cozinha, copa, \
         área de serviço, lavanderia, sala, dormitório, varanda…) unless `kind` gives it; a name that says none is `other`. Lighting: 1 \
         ceiling point of 100 VA up to 6 m² and 60 VA more for each whole 4 m² above. Outlets: a bathroom 1; kitchen, pantry, service \
         area, laundry one for each 3.5 m of perimeter; room, bedroom one for each 5 m; veranda 1; the others 1 up to 6 m² and one \
         for each 5 m above. Power: in a bathroom, kitchen, pantry, service area or laundry 600 VA for each of the first 3 points and \
         100 VA for the others; elsewhere 100 VA a point; on the points a room has. Where those rooms have more than 6 points \
         together `alternative: true` takes 600 VA for the first 2 of each (`alternative_possible` says when). A kitchen or pantry \
         also needs 2 outlets over the sink's counter (`counter_outlets`). Not applied: the exceptions to the lighting point and to \
         a veranda's outlet, the placement of the outlets and the TUE (`not_covered`). It has no shortcut: Revit has no tool for it. \
         It changes nothing",
        load_points,
    ),
    other(
        "dr_check",
        ui_msg!("Check Residual-Current Protection"),
        "{circuits: [{name, points: [{place, kind, rating?, height?, outdoor?}], residual?, it_continuity?}], building?: residential|other, standard?} \
         which circuits NBR 5410:2004 asks additional protection by a high-sensitivity residual-current device (DR, 30 mA at most) \
         for. The rules are the project's electrical code's `rcd` section (NBR 5410 in BIMCraft's codes, every rule naming its \
         source), as the project or an amendment changed them; `standard` names a set of BIMCraft's instead, and the answer gives `standard`, `standard_source` and, \
         for each circuit, the `sources` of its `reasons`. A circuit's `points` are what it serves: `place` is bath (a place with a bathtub or a shower), external, kitchen (or \
         pantry-kitchen), laundry, service (service area), garage, wet (another wet internal area) or dry; `kind` is outlet, lighting or \
         fixed (another point of use); `rating` an outlet's rated current in A (32 A at most is covered; unknown, it is taken as covered), \
         `height` a light's in mm (in a dwelling a light 2500 mm up or more in the wet rooms is left out), `outdoor` an internal outlet \
         that may feed equipment outdoors. It is needed where any point is in a bath place, an outlet is in an external area or may \
         feed equipment outdoors, and, in a dwelling (the default `building`), any point is in a kitchen, laundry, service area, garage \
         or wet internal area (outside a dwelling, only their outlets). `it_continuity` marks an IT circuit that must not be cut, for \
         the safety of persons or to keep lives, which is left out (`exempt`). `residual` is the rated residual current of the device \
         the circuit has, in mA: `ok` is whether it is 30 or less, and `missing` names the circuits that need one and have none. \
         Not covered: the further rules for the volumes of a bathroom and for swimming pools (`not_covered`). It has no shortcut: \
         Revit has no tool for it. It changes nothing",
        dr_check,
    ),
    other(
        "bath_volumes",
        ui_msg!("Check Bathroom Volumes"),
        "{fixture: {outline?: [[x, y], …], shower?: [x, y], floor?, rim?}, things: [{name?, kind, at: [x, y, z], ip?, class?, supply?, voltage?, rcd?, serving?}], public?, standard?} \
         which of the volumes around a bathtub or a shower each thing stands in, and whether it may stand there, as NBR 5410:2004 \
         item 9.1 asks. The numbers are the project's electrical code's `bath_volumes` section (NBR 5410 in BIMCraft's codes, every \
         volume and every thing it allows naming its source), as the project or an amendment changed them; `standard` names a set of \
         BIMCraft's instead. `fixture` is the \
         tub, tray or recess in plan (`outline`, mm) or the outlet of a shower with no tray (`shower`), `floor` the level one stands on \
         (mm, 0 by default) and `rim` the tub's rim above it (mm, 0 by default). Volume 0 is the inside up to the rim (none for a shower \
         with no tray); 1 over it up to 2.25 m (0.6 m round a shower with no tray); 2 out 0.60 m more, up to 3 m, so over volume 1 \
         too; 3 out 2.40 m more, up to 2.25 m. A thing's `kind` is outlet, switch (any device that protects, isolates or controls), \
         box (a junction box; `serving` when it connects only equipment of these volumes), luminaire, heater (a water heater) or \
         equipment; `ip` the second digit of its IP code, `class` I, II or III, `supply` mains (the default), selv (with `voltage`, V) \
         or separation (its own separating transformer), `rcd` the residual-current device that protects it, mA. Each comes back \
         with its `volume` (null outside them all), the least `ip_min` there (IPX7, 4, 3 and 1; IPX5 in volumes 2 and 3 of a \
         `public` bathroom), `allowed`, `ok` (allowed, with an IP known and enough), `why` and `sources`; `failing` names the \
         things that are not `ok`. In volume 0 only SELV up to 12 V; no outlet or switch in volumes 0 to 2 (a switch at SELV \
         excepted); a heater of class I or II in volume 1 and 2, a luminaire of class II in volume 2; an outlet in volume 3 by \
         separation, SELV or a residual-current device of 30 mA at most. The volumes are measured straight: the walls and \
         partitions they go around are not seen (`not_covered`), so what stands behind one is taken as inside. It has no \
         shortcut: Revit has no tool for it. It changes nothing",
        bath_volumes,
    ),
    other(
        "dps_check",
        ui_msg!("Check Surge Protection"),
        "{region: AQ1|AQ2|AQ3, overhead?, accepted_risk?, risk_to_people?, purpose?: line|direct|both, earthing?: TT|TN-S|TN-C|IT, \
         uo?, before_dr?, system?: 120/208|127/220|220/380|230/400|277/480|400/690, neutral?, phases?: 1|3, existing?, signal_lines?: [telephone|data|video|tv|antenna|interconnection]} surge protection (DPS) of \
         a power line as NBR 5410:2004 asks. It is required where the line is `overhead` (wholly or partly, or the installation has an \
         overhead line itself) and the `region` is AQ2 (more than 25 days of thunderstorms a year), or in any AQ3 region (5.4.2.1.1); \
         `accepted_risk` is the project taking a calculated risk the standard allows, never where the omission may put people at risk \
         (`risk_to_people`), and `exempt` says it was taken. When it is required the reply gives where it stands by its `purpose` \
         (line, the default: surges the line carries and switching surges, at the entry or the main board; direct: lightning on the \
         building, at the entry; both; `existing` adds the meter box of an existing individual unit), with `earthing` (and whether the \
         line has a `neutral`, yes by default) the connection scheme or schemes of Figure 13, with `phases` (3 by default) the least \
         nominal discharge current (5 kA for each mode; 20 kA three-phase or 10 kA single-phase between the neutral and the PE of \
         scheme 3) and impulse current (12.5 kA; 50 or 25 kA there), and the connecting conductors (4 mm² copper at least, 16 mm² \
         against direct lightning, 0.5 m in all). With `earthing`, `uc_min` is the least continuous operating voltage Uc of Tabela 49 for \
         each pair of points the device connects (1.1 Uo; Uo between the neutral and the PE; √3 Uo phase to PE in IT; U in IT without a \
         neutral), in volts when `uo`, the phase-to-neutral voltage, is given. `signal_lines` are the external signal lines, each protected at the entry. Not \
         covered: the overcurrent device of the DPS (6.3.5.2.5) and coordination (`not_covered`). `before_dr` is for a DPS upstream of \
         a DR, which in TT takes scheme 3 only (6.3.5.2.6 b); with `earthing` the reply also gives the follow current between neutral \
         and PE and the short-circuit the DPS must withstand (6.3.5.2.4 e). It has no shortcut: Revit has no tool for it. It changes nothing",
        dps_check,
    ),
    other(
        "demand",
        ui_msg!("Demand and Service Category"),
        "{utility?: CPFL|ENEL|CELESC, building?: residential|other, system?: 127/220|220/380, area?, outlets?, lighting_points?, \
         lighting_outlets?: {use, kw, pf?}, heaters?, boilers?, appliances?, stoves?: [{w, count?}], air_conditioners?: [{btu | va and w, \
         count?}], air_use?: residential|commercial, motors?: [{cv, phases: 1|3 | kva and kw, count?}], special?: [{kind: arc_weld|\
         resistance_weld|xray, kw, count?}], hydromassage?: [{w, count?}]} the demand D (kVA) of an installation and the category of \
         service it asks of the `utility`, by that utility's own standard, since NBR 5410 gives no demand factors. `utility` is \
         the one the project is held to in Manage > Building Codes when not given, else required: CPFL (GED 13 version 46.0, 19/03/2026: CPFL Paulista, Piratininga, Santa Cruz and RGE) or ENEL (GRI-0017 version 02, \
         06/03/2025) or CELESC (N-321.0001, revision of December 2025), or one whose categories are a building code's (the `entrance` section of its amendment over NBR 5410, as the project \
         changed it where the project holds it): \
         FECOERGS (the RIC BT REGD 035.01.06 of Rio Grande do Sul's cooperatives; a member such as COPREL or CERTEL by its own name, \
         with its own changes), HIDROPAN (RIC 2014), ENERGISA (NDU 001 version 7.0; a company such as EMT by its own name), \
         EQUATORIAL (NT.00001 revision 09) or COPEL (NTC 901100); any other is refused until its tables are added. A utility of the data takes \
         `{utility, system?, entrance?: individual|metering_centre, installed_kw?, demand_kva?, phases?: 1|2|3}`: `system` and \
         `entrance` name its table (the first of the file by default; a table the standard gives only some `members`, as Energisa's \
         Tabela 16, is refused to the others), and the category is the first row whose installed load and \
         demand hold the unit, with its breaker (two values where either will do), measurement and the other `columns` as printed, \
         each explained; `candidates` names every row that holds it, and a row that goes by what was not given is named in \
         `category_note`; `changed_by` cites a member's own document. CELESC, too, leaves the demand to the designer: `{utility: CELESC, network?: 220/380|220/440, installed_kw, phases?: \
         1|2|3, demand_kva?}` gives the category of Tabela 01 by the installed load (A single-phase 220 V, M single-phase \
         220/440 V, B two-phase, C three-phase), its breaker, phases and wires, the connection and entry branches and the \
         earthing conductor; `phases` picks the supply an appliance asks for whatever the load. ENEL does not work out a \
         demand, for its specification leaves it \
         to the designer (Anexo A, note 11): `{utility: ENEL, network: aerial|aerial_120_240|underground|underground_submersible, installed_kw, \
         phases?: 1|2|3, demand_kva?}` frames the supply by the installed load in kW: Anexo A (aerial, 127/220 V), C (aerial, 120/240 V), \
         D (underground, surface, 127/220 V) or E (underground, submersible): the category (E with its junction box), the breaker, the connection and entry branches, the earthing conductor and the measurement; where two \
         categories hold the load (B1 and C1 of A, from 10 to 11 kW) `candidates` names both and `phases` picks one. `network: aerial_delta` (Anexo B, 120/240 V \
         delta with a neutral) goes by `demand_current_a`, the designer's demand current in A, and gives the smallest breaker that holds it. \
         `demand_kva` is carried as the designer gives it. For CPFL: `D = a + b + c + d + e + f + g + h + i`: a lighting and outlets (in a dwelling, `area` m² \
         gives the least outlets of Tabela 2, or `outlets` above 250 m² (100 W each, and the kitchen's 3 of 600 W), and `lighting_points` of \
         100 W; in another building `lighting_outlets` declares its `use` (auditorium, shop, barbershop, club, school, office, garage, hospital, \
         hotel, church, industry, restaurant), kW and power factor, by Tabela 15), b `heaters` (showers, taps, instant heaters, irons: Tabela 4 \
         by their number in all), c `boilers` (Tabela 5), d `appliances` (dryers, ovens, dishwashers, microwaves: Tabela 6), e `stoves` \
         (Tabela 7), f `air_conditioners` (a `btu` of Tabela 8, or `va` and `w`; a factor of 1, or Tabela 9 for `air_use` commercial), g \
         `motors` (a `cv` of Tabela 13 or 14 with its `phases`, or `kva` and `kw`; Tabela 10 by rank, the biggest first), h `special` \
         equipment (Tabela 11, power factor 0.75), i `hydromassage` (Tabela 10). `w` is the power of one appliance in watts. It replies the \
         installed load (kW), each term, D, and the `category` of Tabelas 1A to 1C (`system` 127/220, the default, or 220/380) with its breaker, \
         copper cable and its aluminium alternative, conduit and earthing conductor: by the installed load up to 25 kW, by D above, `null` where the table ends (75 kW; D of 76 \
         or 82 kVA). Not covered: the poles, boxes and motor limits of Tabela 1, Tabela 1D, and the starting of motors (Tabela 12) \
         (`not_covered`). It has no shortcut: Revit has no tool for it. It changes nothing",
        demand,
    ),
    other(
        "building_demand",
        ui_msg!("Building Demand"),
        "{utility? | standard?, dwellings: [{count, area | demand | grade}], common?: {class: kW}, common_demand?, special?, commercial?, \
         premises?: {use: m²}, as_printed?} the demand of a building of dwellings, for its supply, by the method of a `utility` or a \
         `standard` (each the `building_demand` section of a utility's amendment or a country's code; the project's own, as it \
         changed it, where neither is given: CELESC N-321.0003, CEMIG ND-5.2, FECOERGS REGD 035.01.06, HIDROPAN RIC BT 2014, \
         Spain's ITC-BT-10, Portugal's RTIEBT 803.2.4.3, France's NF C 14-100 (SéQuélec GP 16) and the US NEC 220.84; any other is \
         refused until its entry is added). Given neither, it is the method of the utility's amendment or the country's code the \
         project is held to (`building_code {discipline: electrical, set | amendments}`), and refused when it holds none. D = factor · F(n) · d + common + special + \
         commercial + premises: d is one dwelling's demand, by the `area` (m²) of each group (the mean area weighted by `count`, \
         looked up in the method's table, an area between two rows taking the next one up) or, where the method takes it, each group's `demand` or a \
         `grade` naming one (ITC-BT-10: basic, elevated; RTIEBT: 1 room, 2-6 rooms, 7+ rooms; GP 16: student, 1-2 rooms, 3-5 rooms, \
         6+ rooms); F(n) the method's diversity factor, an equivalent number of dwellings, or n times a `coefficient` for each \
         dwelling where the method prints one (RTIEBT, GP 16, NEC 220.84, which so weigh the sum of the dwellings' demands); factor \
         its constant (1.2 for Celesc, Fecoergs and Hidropan, 1.4 for Cemig), on the common areas too where the method says (Celesc). \
         `common` is the common areas' installed load in kW by class (Celesc: lighting, outlets), turned into demand by the method's \
         bands; `common_demand` the common areas' demand worked out apart (lifts, pumps), `special` loads that count whole (an electric \
         vehicle charging station), `commercial` the shops' demand and `premises` floor areas by use where the method gives a load \
         per m² (ITC-BT-10: commercial, garage_natural, garage_forced), all in the method's `unit` (kVA, or kW for ITC-BT-10). Tables \
         are as printed, with errata where other standards print the same table otherwise (`errata` says which were taken; \
         `as_printed` uses the printed values). It replies each term, the demand, the `entrance` its table gives for it (breaker and \
         conductors; `null` without a table or outside it), the `sources`, `notes` and `not_covered`. It has no shortcut: Revit has \
         no tool for it. It changes nothing",
        building_demand,
    ),
    other(
        "water_size",
        ui_msg!("Size Cold Water Pipes"),
        "{fixtures?: {wc, lav, sink, shower, laundry: count}, flow?, method?: weights|sum, dn?, length?, fittings?: {elbow90, elbow45, \
         tee_through, tee_side, gate, globe, check: count}, pressure?, rise?} a cold water pipe of PVC soldável as NBR 5626 asks. The \
         flow is `flow` (L/s), or the design flow of the `fixtures` by the `method` the project chooses: weights (the empirical \
         method, Q = 0.3 √ΣP, never more than the fixtures' own flows; the default) or sum (every fixture at once). The fixture \
         flows and weights are Tigre's (Manual Técnico, page 198), not the standard's; `wc` is the WC with a flush tank only (a flush-valve WC \
         is not in the table here). Without `dn` it replies the smallest DN chosen by speed alone (3 m/s at most; the pressure is \
         not used to choose it); with `dn`, whether that pipe keeps the speed. The head loss is Darcy-Weisbach (Colebrook, PVC at \
         20 °C) over `length` (mm) plus the equivalent length of the `fittings`; with `pressure` (kPa, dynamic, upstream) and `rise` \
         (mm, up) it replies the pressure left at the end, 10 kPa at least at a point of use, and `ok` covers both; without `pressure` \
         `ok` is the speed alone (`ok_covers` says which). It has no shortcut: Revit has no tool for it. It changes nothing",
        water_size,
    ),
    other(
        "reservoir_size",
        ui_msg!("Size Water Reservation"),
        "{daily_l? | people?, per_person_l?, days?, fire_l?, house?, lower_percent?, compartments?, fill_flow?, pumps?, towers?, \
         smallest_l?, peak_l?} the reservation of a building as NBR 5626:2020 asks. The day's consumption is `daily_l` (litres), or \
         `people` times `per_person_l`: the standard gives no litres per person, so it is the project's own assumption and the reply \
         says so. The potable volume is `days` of it (1 by default, 24 h being the least; 3 at most unless the project shows how the \
         quality is kept) and `fire_l` is kept apart and added (the project's and the fire brigade's, not the standard's). The reply \
         has the refill flow (the day's consumption in 6 h, or 3 h with `house`, a single-family house) and checks each of one kind \
         (current requirement, historical reference, engineering practice, configurable assumption): `fill_flow` (L/s) against that \
         flow, `compartments` of an elevated reservoir (2 at least, a house excepted), `smallest_l` against `peak_l` (the greatest peak \
         over a normal maintenance), `pumps` (2 independent at least) and, with `towers` of 2 or more, the spare pump. A check whose \
         input is not given is `pending` and never stops the others; `ok` is that none failed. `lower_percent` splits the potable \
         volume between the lower and the upper reservoir, a choice of the project's; the usual split is only a suggestion. It \
         leaves out the pump's head and the recalque pipe. It changes nothing",
        reservoir_size,
    ),
    other(
        "storm_size",
        ui_msg!("Size a Storm Drain"),
        "{kind: downpipe|horizontal, area?, rainfall?, flow?, outlet?: edge|funnel, gutter?, length?, slope?, inside?} a storm drain as \
         NBR 10844 asks. The flow is `flow` (L/min), or the rain on `area` (m², as the standard counts a roof) at `rainfall` (mm/h; \
         150 by default, which the standard allows for up to 100 m² only: above that `rainfall` is required): Q = I·A/60. A `downpipe` (condutor vertical) takes the inner diameter of the \
         standard's Figure 3 abacuses by Q, the water depth in the gutter `gutter` (50 to 100 mm), its `length` (mm, 0.3 m or more) \
         and the gutter's `outlet` (edge: sharp-edged, the default; funnel); 70 mm inside at least. A `horizontal` drain takes \
         Manning at two thirds full (n 0.011, PVC only, from the standard's Table 2) at its `slope` (a fraction, 0.005 at least): the inner \
         diameter it needs, and with `inside` (mm) whether that pipe carries the flow. Off the abacuses (more than 150 mm inside) \
         nothing is read. A key that does not apply to the `kind`, or `flow` together with `area`, is an error. It has no shortcut: \
         Revit has no tool for it. It changes nothing",
        storm_size,
    ),
    other(
        "library",
        ui_msg!("Library"),
        "{kind?, name?} the project's library with its ids and GUIDs, as elements have them: each type (`kind` \
         `type:wall`, `type:door`, `type:beam`…), material, picture, family, parameter, view filter and template \
         (`view-filter`, `view-template`), phase, phase filter, design option set and design option (`option-set`, \
         `design-option`, named `set: option`), family type and family parameter (`family-type`, `family-parameter`, named \
         `family: name`); and `parts`, what entries hold that has its own id and GUID: each type's layers and each family's \
         forms and symbols (`kind` `layer`, `form`, `symbol`; `name` the type's or the family's). Wherever a command takes \
         an entry by name, its GUID does too",
        library,
    ),
    other(
        "select_by_id",
        ui_msg!("Select by ID"),
        "{text} the elements a list names, each by its id, its GUID (dashes and braces or not) or its IFC GlobalId, \
         separated by spaces, commas, semicolons or lines: `ids` found, each once in the order named, `missing` (what named \
         none), and `plan` and `extent` ([[x, y], [x, y]] mm), the level's plan that shows them and where; it selects nothing \
         itself, a front end does",
        select_by_id,
    )
    .menu("Manage > Select by ID"),
    other(
        "ids_of",
        ui_msg!("IDs of Selection"),
        "{ids: [id or GUID, …]} what names each element: its `id`, its `guid`, its `ifc` GlobalId, its `category` and its \
         `name` (or type, number, mark)",
        ids_of,
    )
    .menu("Manage > IDs of Selection"),
    other(
        "select_instances",
        ui_msg!("Select All Instances"),
        "{ids?: [id or GUID, ...], category?, family?, type?, within?: [id or GUID, ...]} \
         instances of the selected elements' types, or of a browser type (`category` and `type`, or `family` and `type`). \
         Returns `ids` in model order. With `within`, only those candidates are considered (empty means none); \
         omit it for the entire project. This query changes neither the model nor undo history",
        select_instances,
    ),
    other(
        "filter_selection",
        ui_msg!("Filter"),
        "{ids: [id or GUID, …], by?, keep?: [value, …]} Revit's Filter on a selection: `groups` [{value, count, ids}, …], \
         the values `by` takes among the elements (by default `Category`, whose values are categories' keys: wall, door, \
         detail_line…; else a parameter as `fields` lists them, values as schedules show them, `\"\"` for none), and \
         `fields`, the parameters every one of them has, to filter by. With `keep`, `ids`: those holding one of its values, \
         the selection to keep; it selects nothing itself, a front end does",
        filter_selection,
    ),
    other(
        "elements",
        ui_msg!("Elements"),
        "{category?, level?, field?, value?, host?, room?, bounds?: [[min x,y,z],[max x,y,z]], limit?, offset?} elements with their `id` (six digits, what commands take) and `guid` (made once, \
         never changed), fields and derived values (length, height, area_m2…; a component's `room`, the GUID of the room \
         its family's room calculation point, else its insertion point, is in); what an element points at (its level, host, \
         view…) it holds by GUID. Wherever a command takes an element, its id or its GUID will do. `field` is one its category's \
         schedule has (`Type`, `Mark`, a project parameter), and `value` what it holds: text in any case, a number (mm, m² for \
         an area), yes or no, or `\"\"` for text holding none; without `value`, those holding one (a yes or no reads no when unset). \
         `host` is an element (id or GUID) whose hosted elements to list: the doors and windows in a wall, a component on a \
         wall's, floor's, ceiling's or roof's face or on a reference plane, the reinforcing bars in a beam, column, footing or \
         floor, a railing along a stair or a ramp; `room` is a room (id or GUID) whose components to list: those its volume \
         holds, as an element's `room` field shows. `structuralframing` lists the framing members a plugin materialized \
         (`framing_members`), with `role`, `section`, `length`, `volume_m3`, `mass_kg`, `key`, `host` and `system`; \
         `framingsystem` lists their systems (kind, host or path, rule and members). `bounds` keeps elements whose 3D bounds \
         intersect the box in internal mm and reports those without bounds before paging",
        elements,
    ),
    other(
        "carrier_fill",
        ui_msg!("Check Measured Carrier Fill"),
        "{id:conduit or cable tray id|GUID, profile:nbr5410_2004|ru_sp76_2016_max_fill, areas:[mm²,…], inside_diameter?:mm, enclosure?:blind_box|lidded_box, inside_width?:mm, inside_depth?:mm} check maximum fill from the type's clear_section or from explicit measurements. Give one positive area including the insulation and sheath per cable or conductor. NBR takes a round conduit. SP 76 takes a rectangular box with an enclosure. The result includes count, capacity and whether it fits",
        carrier::carrier_fill,
    ),
    other_files(
        "catalogue_export",
        ui_msg!("Export ODS Catalogue"),
        "{path:ODS} export conduit, cable tray, wire and cable geometry types with their library GUIDs to an editable ODS workbook",
        catalogue::catalogue_export,
        Files::Write,
    ),
    edit_files(
        "catalogue_import",
        ui_msg!("Import ODS Catalogue"),
        &[],
        "{path:ODS} apply the first sheet of a catalogue_export workbook. Keep GUIDs for existing types and leave them blank for new types. Dimensions in millimetres. One undo step",
        catalogue::catalogue_import,
        Files::Read,
    ),
    other_files(
        "odt_template",
        ui_msg!("Fill ODT Template"),
        "{template:ODT, path:ODT, fields:{name:string,…}} copy one ODT and replace only existing text:variable-set values. Every named variable must occur exactly once; computed text:formula fields are left untouched. Other XML, styles, images, links and manual text are preserved; the template and project are unchanged. Writes atomically; at most 256 fields, 256 ZIP entries, 32 MiB content.xml and 256 MiB input/output",
        writer::odt_template,
        Files::Write,
    ),
    other_files(
        "odt_set",
        ui_msg!("Copy ODT Document Set"),
        "{templates:[ODT/ODM,…], path:new directory, fields:{name:string,…}} copy up to 32 linked ODT/ODM documents. Rewrites section links to copied members and validates referenced sections. Fills named variables wherever present. Publishes the complete set into a new directory. Up to 256 MiB total input and output",
        writer::odt_set,
        Files::Write,
    ),
    other_files(
        "bcf_read",
        ui_msg!("Read BCF Issues"),
        "{path} list topics, viewpoints, cameras and named components in a BCF 2.1 or 3.0 archive",
        crate::bcf::read,
        Files::Read,
    ),
    edit_files(
        "bcf_view",
        ui_msg!("Open BCF Viewpoint"),
        &[],
        "{path, topic:GUID, viewpoint?:GUID} create a project 3D view from this BCF viewpoint (the topic's first camera if omitted); return view id, selected elements and unresolved component references",
        crate::bcf::open,
        Files::Read,
    ),
    other_files(
        "clash_export",
        ui_msg!("Export Clash Report"),
        "{a:[categories], b:[categories], links?:false, exclude?:[link names, paths or GUIDs], path, version?:2.1|3.0} run clash and write a BCF topic and viewpoint per clash; returns the topic count and check report",
        crate::clash::export,
        Files::Write,
    ),
    other(
        "clash",
        ui_msg!("Clash Detection"),
        "{a:[categories], b:[categories], links?:false, exclude?:[link names, paths or GUIDs]} check pairs of tessellated closed solids. Reports overlapping volume in mm3, source GUIDs, link participation and skipped geometry. Linked checks include host against links and separate link instances against each other, one level deep",
        crate::clash::command,
    ),
    other(
        "sun",
        ui_msg!("Sun Position"),
        "{date: YYYY-MM-DD, time: HH:MM[:SS], utc_offset_minutes?: 0, latitude?, longitude?} geometric solar altitude and azimuth clockwise from true north, in degrees, using NOAA's approximation. The observer is the active project's WGS84 position unless latitude and longitude (east positive) are both given. A sun directly above or below has no azimuth",
        crate::sun::command,
    ),
];

// ---------- parameters ----------

/// The longest an error message is, in characters: a message that repeats what it was given (a list of a hundred thousand ids)
/// is cut, and says by how much.
const MAX_MESSAGE: usize = 2000;

pub(crate) fn bad(cmd: &str, msg: impl std::fmt::Display) -> String {
    let text = format!("{cmd}: {msg}");
    match text.char_indices().nth(MAX_MESSAGE) {
        Some((cut, _)) => format!("{}… ({} more characters)", &text[..cut], text[cut..].chars().count()),
        None => text,
    }
}

fn absent(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null))
}

/// `[x, y]` in mm, finite and within the model's limits.
fn point(v: &Value) -> Option<P2> {
    let p = match v.as_array()?.as_slice() {
        [x, y] => P2(x.as_f64()?, y.as_f64()?),
        _ => return None,
    };
    (p.is_finite() && p.0.abs() <= MAX_COORD && p.1.abs() <= MAX_COORD).then_some(p)
}

pub(crate) fn point_opt(c: &str, p: &Value, key: &str) -> Result<Option<P2>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => point(v).map(Some).ok_or_else(|| bad(c, format!("`{key}` must be a point [x, y] in mm, got {v}"))),
        None => Ok(None),
    }
}

fn point_req(c: &str, p: &Value, key: &str) -> Result<P2, String> {
    point_opt(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` [x, y] is required")))
}

fn points(c: &str, p: &Value, key: &str) -> Result<Vec<P2>, String> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad(c, format!("`{key}` [[x, y], …] is required")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`{key}` has more than {MAX_POINTS} points")));
    }
    a.iter().map(|v| point(v).ok_or_else(|| bad(c, format!("`{key}`: {v} is not a point [x, y] in mm")))).collect()
}

/// `[x, y, z]` in mm, finite and within the model's limits.
fn point3(v: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = v.as_array()?.as_slice() else { return None };
    let p = [x.as_f64()?, y.as_f64()?, z.as_f64()?];
    p.iter().all(|c| c.is_finite() && c.abs() <= MAX_COORD).then_some(p)
}

fn points3(c: &str, p: &Value, key: &str) -> Result<Vec<[f64; 3]>, String> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad(c, format!("`{key}` [[x, y, z], …] is required")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`{key}` has more than {MAX_POINTS} points")));
    }
    a.iter().map(|v| point3(v).ok_or_else(|| bad(c, format!("`{key}`: {v} is not a point [x, y, z] in mm")))).collect()
}

pub(crate) fn num(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a number in mm, got {v}"))),
        None => Ok(None),
    }
}

/// `key` as an angle in degrees, finite and within [`MAX_COORD`]; none when absent.
fn angle_param(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be an angle in degrees, got {v}"))),
        None => Ok(None),
    }
}

pub(crate) fn flag(c: &str, p: &Value, key: &str) -> Result<bool, String> {
    Ok(optional_flag(c, p, key)?.unwrap_or(false))
}

/// [`flag`], or `None` where it isn't given.
pub(crate) fn optional_flag(c: &str, p: &Value, key: &str) -> Result<Option<bool>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
        None => Ok(None),
    }
}

/// [`flag`], `or` where it isn't given.
fn flag_or(c: &str, p: &Value, key: &str, or: bool) -> Result<bool, String> {
    if absent(p.get(key)) { Ok(or) } else { flag(c, p, key) }
}

pub(crate) fn string(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= MAX_TEXT => Ok(Some(s.clone())),
        Some(v) => Err(bad(c, format!("`{key}` must be text of at most {MAX_TEXT} characters, got {v}"))),
        None => Ok(None),
    }
}

/// How a door or a window opens, by its name; blank, not said.
fn operation(c: &str, name: &str) -> Result<Option<crate::model::Operation>, String> {
    if name.trim().is_empty() {
        return Ok(None);
    }
    crate::model::Operation::parse(name).map(Some).ok_or_else(|| {
        let names: Vec<&str> = crate::model::Operation::ALL.iter().map(|o| o.name()).collect();
        bad(c, format!("`operation` is one of {}, not `{name}`", names.join(", ")))
    })
}

/// An element of `m` by its id, or its GUID.
pub(crate) fn element_id(c: &str, m: &Model, v: &Value) -> Result<Id, String> {
    let g = serde_json::from_value::<Guid>(v.clone()).map_err(|_| bad(c, format!("{v} is not an element id or GUID")))?;
    m.elements.id(g).ok_or_else(|| bad(c, format!("no element {g}")))
}

/// `ids` [id, …], or one `id`: elements of the model, by id or GUID, each once, in the order given.
pub(crate) fn ids_param(c: &str, m: &Model, p: &Value) -> Result<Vec<Id>, String> {
    ids_param_with_limit(c, m, p, MAX_POINTS)
}

/// Queries may name an entire large project's selection rather than a drawing's points.
fn ids_param_with_limit(c: &str, m: &Model, p: &Value, limit: usize) -> Result<Vec<Id>, String> {
    let as_id = |v: &Value| element_id(c, m, v);
    let ids: Vec<Id> = match (p.get("ids"), p.get("id")) {
        (Some(Value::Array(a)), _) if a.len() <= limit => a.iter().map(as_id).collect::<Result<_, _>>()?,
        (Some(Value::Array(_)), _) => return Err(bad(c, format!("`ids` lists more than {limit} elements"))),
        (v, Some(one)) if absent(v) => vec![as_id(one)?],
        _ => return Err(bad(c, "`ids` [id, …] is required")),
    };
    if let Some(missing) = ids.iter().find(|id| !m.elements.contains_key(id)) {
        return Err(bad(c, format!("no element {missing}")));
    }
    let mut seen = BTreeSet::new();
    Ok(ids.into_iter().filter(|id| seen.insert(*id)).collect())
}

/// `key`, an element by its id or its GUID, if given: as its GUID, or as the id given until the model resolves it.
fn id_opt(c: &str, p: &Value, key: &str) -> Result<Option<Guid>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => {
            serde_json::from_value(v.clone()).map(Some).map_err(|_| bad(c, format!("`{key}` must be an element id or GUID, got {v}")))
        }
        None => Ok(None),
    }
}

fn count_opt(c: &str, p: &Value, key: &str, default: usize) -> Result<usize, String> {
    match p.get(key) {
        v if absent(v) => Ok(default),
        Some(v) => {
            v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad(c, format!("`{key}` must be a whole number, got {v}")))
        }
        None => Ok(default),
    }
}

/// `level` by name, id or GUID, as its GUID; the lowest level when not given. A plan view of a level names the level too.
pub(crate) fn level_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<Guid, String> {
    plan_param(c, m, p, key).map(|(level, _)| level)
}

/// The plan `key` names, by name, id or GUID: a level's own plan (the lowest level's when not given), or a plan view of one. It
/// gives the level's GUID, and the plan view's when it is one: what an annotation says it is in.
fn plan_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<(Guid, Option<Guid>), String> {
    let levels = m.levels();
    let id = match p.get(key) {
        v if absent(v) => levels.first().map(|(id, _)| *id).ok_or_else(|| bad(c, "the model has no levels"))?,
        Some(Value::String(n)) if Guid::parse(n).is_none() => levels
            .iter()
            .find(|(_, l)| l.name == *n)
            .map(|(id, _)| *id)
            .or_else(|| m.elements.iter().find_map(|(id, e)| matches!(e, Element::PlanView(v) if v.name == *n).then_some(*id)))
            .ok_or_else(|| {
                let names: Vec<&str> = levels.iter().map(|(_, l)| l.name.as_str()).collect();
                bad(c, format!("no level or plan view named `{n}` (the levels are: {})", names.join(", ")))
            })?,
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|&id| m.plan_level(id).is_some())
            .ok_or_else(|| bad(c, format!("`{key}`: {v} is not a level or a plan view")))?,
        None => return Err(bad(c, "the model has no levels")),
    };
    let level = m.plan_level(id).map(|l| m.guid(l)).unwrap_or_default();
    Ok((level, m.plan_view(id).map(|_| m.guid(id))))
}

/// [`plan_param`] for a tag or a dimension, which may be in a detail (callout) of a plan too: that detail, not its level's plan.
fn annotation_plan_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<(Guid, Option<Guid>), String> {
    let (level, view) = plan_param(c, m, p, key)?;
    let detail = match p.get(key) {
        Some(v) if !absent(Some(v)) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|id| matches!(m.elements.get(*id), Some(Element::DetailView(_))) && m.plan_level(*id).is_some())
            .map(|id| m.guid(id)),
        _ => None,
    };
    Ok((level, detail.or(view)))
}

/// `ceiling`: whether the annotation a command makes in view `view` goes in its reflected ceiling plan rather than its floor
/// plan. A level's plan and a plan view have one; a section, an elevation, a detail and a sheet don't.
fn ceiling_param(c: &str, m: &Model, p: &Value, view: impl Key) -> Result<bool, String> {
    let up = flag(c, p, "ceiling")?;
    if up && !matches!(m.elements.get(view), Some(Element::Level(_) | Element::PlanView(_))) {
        return Err(bad(c, "`ceiling`: only a level's plan or a plan view has a ceiling plan to put it in"));
    }
    Ok(up)
}

/// `view` by name, id or GUID: a level's plan, a section, an elevation, a schedule or a 3D view, or with `sheets` a sheet
/// by its number; when not given, the plan of `level` (the lowest by default).
pub(crate) fn view_param(c: &str, m: &Model, p: &Value, sheets: bool) -> Result<Id, String> {
    let plan = || plan_param(c, m, p, "level").map(|(level, view)| m.elements.id(view.unwrap_or(level)).unwrap_or_default());
    match p.get("view") {
        v if absent(v) => plan(),
        Some(Value::String(n)) if Guid::parse(n).is_none() => {
            let sheet = || m.sheets().into_iter().find(|id| m.sheet(*id).is_some_and(|sh| sh.number == *n));
            // The first by id, a view or (with `sheets`) a sheet.
            let found = match (m.view_named(n), if sheets { sheet() } else { None }) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            found.ok_or_else(|| bad(c, format!("no view named `{n}`")))
        }
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .ok_or_else(|| bad(c, format!("`view`: {v} is not a view"))),
        None => plan(),
    }
}

/// `type`, or the category's default ([`Model::default_type`]) when not given. [`Model::check`]
/// reports a name that doesn't exist, listing the ones that do.
fn type_param(c: &str, p: &Value, m: &Model, category: &str) -> Result<String, String> {
    match string(c, p, "type")? {
        Some(n) => Ok(n),
        None => m.default_type(category).map(String::from).ok_or_else(|| bad(c, "the model has no types for this")),
    }
}

/// `walls` → `wall`: categories in any case, singular or plural.
pub(crate) fn category(s: &str) -> String {
    // `structural column` and `structural_column` are `structuralcolumn`.
    let s: String = s.to_ascii_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    // `mass` and `switch` end in the plural's letter, and an accessory's plural isn't made by it.
    match s.as_str() {
        "mass" | "masses" => "mass".into(),
        "switch" | "switches" => "switch".into(),
        "pipeaccessory" | "pipeaccessories" => "pipeaccessory".into(),
        _ => s.trim_end_matches('s').to_string(),
    }
}

// ---------- derived values ----------

/// mm² as m², to the hundredth.
pub fn m2(mm2: f64) -> f64 {
    (mm2 / 1e4).round() / 100.0
}

/// A stair's or a ramp's runs, each from its foot to its top, and where its last one ends.
fn runs(extra: &mut Map<String, Value>, l: &stairs::Layout) {
    let runs: Vec<[P2; 2]> = l.runs.iter().map(|r| [micron(r.start), micron(r.end())]).collect();
    extra.insert("end".into(), json!(runs.last().map(|r| r[1])));
    extra.insert("runs".into(), json!(runs));
}

/// A planar element's areas and volume as agents read them: `area_m2` (net), `openings_area_m2`,
/// `plan_area_m2` where it has a plan, and `volume_m3` (net).
fn planar_quantities(m: &Model, id: Id, extra: &mut Map<String, Value>) {
    let Some(q) = m.quantities(id) else { return };
    extra.insert("area_m2".into(), json!(m2(q.areas.net)));
    extra.insert("openings_area_m2".into(), json!(m2(q.areas.openings)));
    if let Some(plan) = q.plan {
        extra.insert("plan_area_m2".into(), json!(m2(plan)));
    }
    extra.insert("volume_m3".into(), json!((q.volume / 1e6).round() / 1e3));
}

pub(crate) fn hundredth(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn level_name(m: &Model, id: impl Key) -> String {
    m.level(id).map_or_else(|| format!("level {}", m.shown(id)), |l| l.name.clone())
}

/// How far along a wall's location line the point nearest `p` lies, in mm.
fn along(w: &Wall, p: P2) -> f64 {
    Axis::of(w).project(p).0
}

/// How far `p` is from a wall's centre line.
fn off_centre(m: &Model, w: &Wall, p: P2) -> f64 {
    Axis::of(w).distance(p, walls::centre(m, w))
}

/// The nearest wall at `at` on any level, with the heights it spans: what a level that does not cut it should be told about.
fn wall_elsewhere(m: &Model, at: P2) -> Option<(Id, Guid, f64, f64)> {
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Wall(w) => Some((id, w, off_centre(m, w, at))),
            _ => None,
        })
        .filter(|(_, w, d)| *d <= m.thickness(w) / 2.0 + 100.0)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(id, w, _)| (*id, w.level, m.base_z(w), m.top_z(w)))
}

/// Keep the nearby wall's span and the relevant plan cut in both explicit and inferred-level failures.
fn opening_host_error(c: &str, m: &Model, at: P2, level: Option<Guid>) -> String {
    let where_on = level.map_or_else(|| "any level".into(), |level| level_name(m, level));
    let none = format!("no wall at [{}, {}] on {where_on}", at.0, at.1);
    let fix = if level.is_some() {
        "give the wall that level, or a view range that cuts it"
    } else {
        "give `wall` with `offset`, or a view range that cuts it"
    };
    match wall_elsewhere(m, at) {
        Some((id, host_level, bottom, top)) => {
            let level = level.unwrap_or(host_level);
            bad(
                c,
                format!(
                    "{none}; wall {id} stands there but spans {bottom} to {top} mm and {} cuts at {} mm: {fix}",
                    level_name(m, level),
                    m.plan_range(level).cut
                ),
            )
        }
        None => bad(c, if level.is_some() { none } else { format!("{none}; {fix}") }),
    }
}

/// The wall a plan of `level` cuts nearest `at`, within its half thickness plus 100 mm of its centre
/// line, and how far along it `at` lies.
fn wall_at(m: &Model, level: impl Key, at: P2) -> Option<(Guid, f64)> {
    m.elements
        .with_guids()
        .filter_map(|(_, id, e)| match e {
            Element::Wall(w) if m.cut_by(w, level) => Some((id, w, off_centre(m, w, at))),
            _ => None,
        })
        .filter(|(_, w, d)| *d <= m.thickness(w) / 2.0 + 100.0)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(id, w, _)| (id, along(w, at)))
}

/// The same plan-cut lookup as an explicit level, ordered from ground upwards, then downwards below ground.
fn wall_on_any_level(m: &Model, at: P2) -> Option<(Guid, f64)> {
    let levels = m.levels();
    let ground = levels.partition_point(|(_, level)| level.elevation < 0.0);
    levels[ground..].iter().chain(levels[..ground].iter().rev()).find_map(|(id, _)| wall_at(m, *id, at))
}

/// The outline `floor` gives a floor on `level` by default, along the centre lines of the walls
/// that bound its rooms: the outer outline of the largest piece they make, counter-clockwise; and
/// its courtyards, clockwise from their south-west corners: the loops of those walls standing free
/// inside it, joined to none of the outer walls, with no room in them and in no other loop. A loop
/// joined to the outer walls, or with a room in it, is rooms.
pub fn floor_outline(m: &Model, level: impl Key) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    floor_outline_only(m, level, None)
}

/// [`floor_outline`] along the walls in `only` (none: every wall of the level), so Walls' Outline can follow just the
/// walls picked in the view.
pub fn floor_outline_only(m: &Model, level: impl Key, only: Option<&BTreeSet<Id>>) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    let level = m.guid(level);
    // Each piece's outline, clockwise, the largest first.
    let mut pieces: Vec<Vec<P2>> =
        geom::faces(&outline_lines(m, &level, only), TOL).into_iter().filter(|f| geom::area(f) < -TOL * TOL).collect();
    pieces.sort_by(|a, b| geom::area(a).total_cmp(&geom::area(b)));
    let (outer, inner) = pieces.split_first()?;
    // The loops standing free inside the outline: the other pieces, inside it. Whether loop `a`
    // stands inside another; the innermost loop round a point, and so the loops rooms are in.
    let loops: Vec<&Vec<P2>> = inner.iter().filter(|f| f.iter().all(|q| geom::contains(outer, *q))).collect();
    let nested = |a: usize| (0..loops.len()).any(|b| b != a && loops[a].iter().all(|q| geom::contains(loops[b], *q)));
    let around = |p: P2| {
        (0..loops.len()).filter(|&a| geom::contains(loops[a], p)).max_by(|&a, &b| geom::area(loops[a]).total_cmp(&geom::area(loops[b])))
    };
    let indoors: Vec<usize> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Room(r) if r.level == level => around(r.point),
            _ => None,
        })
        .collect();
    // Courtyards: the outermost loops, outdoors.
    let courtyards = (0..loops.len()).filter(|&a| !nested(a) && !indoors.contains(&a)).map(|a| tidy(loops[a])).collect();
    Some((outer.iter().rev().copied().collect(), courtyards))
}

/// The centre lines of the walls of `level` in `only` (none: all of them), as segments, as [`floor_outline`] reads them.
fn outline_lines(m: &Model, level: &Guid, only: Option<&BTreeSet<Id>>) -> Vec<(P2, P2)> {
    let Some(only) = only else { return m.wall_lines(*level) };
    let mut lines = Vec::new();
    for id in m.bounding_walls(level, false) {
        if only.contains(&id) {
            lines.extend(geom::ring_edges(&walls::centre_line(m, id)));
        }
    }
    lines
}

/// The outline `floor` gives a floor on `level` along a face of the walls around it, out `offset` mm from that face,
/// and its courtyards: the face of each wall that the floor lies on. `Interior...` is the side the floor is on, and
/// `Exterior...` the other, so a core outline is a slab to the core faces, inside the finish. A positive offset moves
/// the line away from the wall, as the Options Bar's Offset does. A wall with no structural layer is an error when a
/// core face is asked for, naming it; a centre outline with no offset is [`floor_outline`].
pub fn floor_outline_faces(m: &Model, level: impl Key, face: WallFace, offset: f64) -> Result<(Vec<P2>, Vec<Vec<P2>>), String> {
    floor_outline_faces_of(m, level, face, offset, None, false)
}

/// [`floor_outline_faces`] along the walls in `only` (none: every wall of the level), so Walls' Outline can follow just
/// the walls picked in the view.
pub fn floor_outline_faces_of(
    m: &Model,
    level: impl Key,
    face: WallFace,
    offset: f64,
    only: Option<&BTreeSet<Id>>,
    centre_outward: bool,
) -> Result<(Vec<P2>, Vec<Vec<P2>>), String> {
    let level = m.guid(level);
    if face == WallFace::Centre && offset == 0.0 {
        return floor_outline_only(m, level, only)
            .ok_or_else(|| format!("no walls enclose an area on {}; give `boundary`", level_name(m, level)));
    }
    // The centre-line outline says which side of each wall the floor is on.
    let mut pieces: Vec<Vec<P2>> =
        geom::faces(&outline_lines(m, &level, only), TOL).into_iter().filter(|f| geom::area(f) < -TOL * TOL).collect();
    pieces.sort_by(|a, b| geom::area(a).total_cmp(&geom::area(b)));
    let (outer, inner) = match pieces.split_first() {
        Some((outer, inner)) => (outer, inner),
        None => return Err(format!("no walls enclose an area on {}; give `boundary`", level_name(m, level))),
    };
    let loops: Vec<&Vec<P2>> = inner.iter().filter(|f| f.iter().all(|q| geom::contains(outer, *q))).collect();
    let nested = |a: usize| (0..loops.len()).any(|b| b != a && loops[a].iter().all(|q| geom::contains(loops[b], *q)));
    let around = |p: P2| {
        (0..loops.len()).filter(|&a| geom::contains(loops[a], p)).max_by(|&a, &b| geom::area(loops[a]).total_cmp(&geom::area(loops[b])))
    };
    let indoors: Vec<usize> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Room(r) if r.level == level => around(r.point),
            _ => None,
        })
        .collect();
    let courtyards: Vec<Vec<P2>> = (0..loops.len()).filter(|&a| !nested(a) && !indoors.contains(&a)).map(|a| tidy(loops[a])).collect();
    let inside = |q: P2| geom::contains(outer, q) && !courtyards.iter().any(|c| geom::contains(c, q));
    let mut lines: Vec<Vec<P2>> = Vec::new();
    let mut thickest: f64 = TOL;
    for id in m.bounding_walls(&level, false).collect::<Vec<_>>() {
        if only.is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let Some(w) = m.wall(id) else { continue };
        let (ext, int) = walls::faces(m, w);
        let thickness = (ext - int).abs();
        thickest = thickest.max(thickness);
        let axis = Axis::of(w);
        let mid = axis.length() / 2.0;
        // Just off either face: which side the floor's area is on.
        let probe = thickness / 2.0 + 1.0;
        let inside_left = match (inside(axis.at(mid, probe)), inside(axis.at(mid, -probe))) {
            (true, false) => true,
            (false, true) => false,
            // A wall wholly inside the floor, or outside it (a partition): the left side, as a floor round the room.
            _ => true,
        };
        let side_left = match face {
            WallFace::Centre => true,
            WallFace::ExteriorFinish | WallFace::ExteriorCore => !inside_left,
            WallFace::InteriorFinish | WallFace::InteriorCore => inside_left,
        };
        let core = face.is_core();
        let resolved = match (face == WallFace::Centre, side_left, core) {
            (true, _, _) => WallFace::Centre,
            (false, true, false) => WallFace::ExteriorFinish,
            (false, false, false) => WallFace::InteriorFinish,
            (false, true, true) => WallFace::ExteriorCore,
            (false, false, true) => WallFace::InteriorCore,
        };
        if core && walls::core_faces(m, w).is_none() {
            return Err(format!(
                "wall {id} ({}): it has no core (its type has no structural layer); give a finish outline, or give the wall a core",
                w.type_name
            ));
        }
        // A centre-line offset goes toward the floor, into the loop, on every wall whatever way it was drawn; Space
        // turns that round to the outside.
        let offset = if face == WallFace::Centre {
            let inward = if inside_left { offset } else { -offset };
            if centre_outward { -inward } else { inward }
        } else {
            offset
        };
        if let Some(line) = walls::face_line(m, id, resolved, offset) {
            let pts = line.points();
            if pts.len() >= 2 {
                lines.push(pts);
            }
        }
    }
    // Lines of walls of different thickness meet at a corner a little apart: each pair of ends that belong to the same
    // corner is run on to the point where their lines cross, so a corner stays square and is not cut at 45°. Offset
    // moves the ends too, so the gap a corner may leave grows with it by twice.
    let reach = thickest + 2.0 * offset.abs() + TOL;
    let ends: Vec<(usize, usize, P2)> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| {
            let last = l.len() - 1;
            [(i, 0, l[0]), (i, last, l[last])]
        })
        .collect();
    let mut joins: Vec<(P2, P2)> = Vec::new();
    let mut met = vec![false; ends.len()];
    for a in 0..ends.len() {
        if met[a] {
            continue;
        }
        let (ai, api, ap) = ends[a];
        let near = (a + 1..ends.len())
            .filter(|&b| !met[b] && ends[b].0 != ai)
            .filter_map(|b| {
                let d = ap.dist(ends[b].2);
                (d <= reach).then_some((b, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((b, _)) = near else { continue };
        let (bi, bpi, bp) = ends[b];
        let way = |li: usize, pi: usize| {
            let pts = &lines[li];
            if pi == 0 { pts.get(1).map(|q| pts[pi] - *q) } else { pts.get(pi - 1).map(|q| pts[pi] - *q) }
        };
        let crossing = way(ai, api).zip(way(bi, bpi)).and_then(|(da, db)| geom::line_intersection(ap, ap + da, bp, bp + db));
        match crossing.filter(|x| x.dist(ap) <= reach && x.dist(bp) <= reach) {
            Some(x) => {
                lines[ai][api] = x;
                lines[bi][bpi] = x;
            }
            // Walls running the same way, or a corner too far to miter: a short segment still closes it.
            None if ap.dist(bp) > TOL => joins.push((ap, bp)),
            None => {}
        }
        met[a] = true;
        met[b] = true;
    }
    let mut segs: Vec<(P2, P2)> = lines.iter().flat_map(|l| geom::ring_edges(l)).collect();
    segs.extend(joins);
    let mut faces: Vec<Vec<P2>> = geom::faces(&segs, TOL).into_iter().filter(|f| geom::area(f) < -TOL * TOL).collect();
    faces.sort_by(|a, b| geom::area(a).total_cmp(&geom::area(b)));
    let (outer, inner) = match faces.split_first() {
        Some((outer, inner)) => (outer, inner),
        None => return Err(format!("no walls enclose an area on {}; give `boundary`", level_name(m, level))),
    };
    let loops: Vec<&Vec<P2>> = inner.iter().filter(|f| f.iter().all(|q| geom::contains(outer, *q))).collect();
    let nested = |a: usize| (0..loops.len()).any(|b| b != a && loops[a].iter().all(|q| geom::contains(loops[b], *q)));
    let around = |p: P2| {
        (0..loops.len()).filter(|&a| geom::contains(loops[a], p)).max_by(|&a, &b| geom::area(loops[a]).total_cmp(&geom::area(loops[b])))
    };
    let indoors: Vec<usize> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Room(r) if r.level == level => around(r.point),
            _ => None,
        })
        .collect();
    let courtyards = (0..loops.len()).filter(|&a| !nested(a) && !indoors.contains(&a)).map(|a| tidy(loops[a])).collect();
    Ok((outer.iter().rev().copied().collect(), courtyards))
}

/// A ring by its corners, to the micron, from its south-west corner.
pub(crate) fn tidy(ring: &[P2]) -> Vec<P2> {
    let mut ring: Vec<P2> = geom::corners(ring).into_iter().map(micron).collect();
    let south_west =
        ring.iter().enumerate().min_by(|(_, a), (_, b)| (a.1, a.0).partial_cmp(&(b.1, b.0)).unwrap_or(std::cmp::Ordering::Equal));
    let first = south_west.map_or(0, |(i, _)| i);
    ring.rotate_left(first);
    ring
}

/// The next in the series `taken` is numbered in: one past its largest number, "1" when there is none.
/// A series is plain numbers ("1", "2") or numbers after a prefix ("P1", "P2", "J-01"); a prefix
/// counts as a series once two marks share it and they outnumber the plain numbers, so a lone "D2"
/// among numbered doors stays an exception. Zero padding is kept ("P09" → "P10"), and the result
/// is never one already taken. A mark longer than a name may be (`MAX_TEXT`) is no part of a series.
/// The next free mark of doors (`door`) or windows.
pub(crate) fn next_mark(m: &Model, door: bool) -> String {
    next_number(m.elements.values().filter_map(|e| match e {
        Element::Door(o) if door => Some(o.mark.as_str()),
        Element::Window(o) if !door => Some(o.mark.as_str()),
        _ => None,
    }))
}

/// The next free room number.
pub(crate) fn next_room_number(m: &Model) -> String {
    next_number(m.elements.values().filter_map(|e| match e {
        Element::Room(r) => Some(r.number.as_str()),
        _ => None,
    }))
}

pub(crate) fn next_number<'a>(taken: impl Iterator<Item = &'a str>) -> String {
    Numbering::new(taken).peek()
}

/// The marks taken, for [`next_number`] asked again and again as they grow by what it gives (an import's doors and rooms):
/// each mark read once as it is taken, not every mark at each.
pub(crate) struct Numbering {
    taken: HashSet<String>,
    /// Each series by its prefix: how many marks it has, its largest number and the width its zero-padded ones keep.
    series: BTreeMap<String, (usize, u64, usize)>,
}

impl Numbering {
    pub(crate) fn new<'a>(taken: impl Iterator<Item = &'a str>) -> Numbering {
        let mut numbering = Numbering { taken: HashSet::new(), series: BTreeMap::new() };
        for t in taken {
            numbering.take(t);
        }
        numbering
    }

    /// `t` taken too.
    pub(crate) fn take(&mut self, t: &str) {
        let t = t.trim();
        self.taken.insert(t.to_string());
        if t.len() > MAX_TEXT {
            return;
        }
        let digits = t.len() - t.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (prefix, number) = t.split_at(t.len() - digits);
        let Ok(n) = number.parse::<u64>() else { return };
        let s = self.series.entry(prefix.to_string()).or_insert((0, 0, 0));
        s.0 += 1;
        s.1 = s.1.max(n);
        if number.len() > 1 && number.starts_with('0') {
            s.2 = s.2.max(digits);
        }
    }

    /// The next number, taken.
    pub(crate) fn next(&mut self) -> String {
        let next = self.peek();
        self.take(&next);
        next
    }

    /// The next number: on in the series most marks are of (numbers alone, unless one with a prefix has more), past every
    /// mark taken.
    fn peek(&self) -> String {
        let plain = self.series.get("").map_or(0, |s| s.0);
        let (prefix, (_, last, width)) = self
            .series
            .iter()
            .filter(|(p, s)| p.is_empty() || (s.0 >= 2 && s.0 > plain))
            .max_by_key(|(p, s)| (s.0, s.1, std::cmp::Reverse(p.as_str())))
            .map_or(("", (0, 0, 0)), |(p, s)| (p.as_str(), *s));
        // A mark longer than a name may be starts no series, so no width passes MAX_TEXT; this keeps it so.
        let width = if prefix.is_empty() { 0 } else { width.min(MAX_TEXT) };
        let mut n = last;
        loop {
            n = n.saturating_add(1);
            let next = format!("{prefix}{n:0width$}");
            if !self.taken.contains(&next) || n == u64::MAX {
                return next;
            }
        }
    }
}

/// Revit-style grid naming: the letter after the last grid's letter, else the next number.
fn next_grid_name(m: &Model) -> String {
    let names: Vec<&str> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Grid(g) => Some(g.name.as_str()),
            _ => None,
        })
        .collect();
    let mut last = names.last().map_or("", |n| n).chars();
    let letter = match (last.next(), last.next()) {
        (Some(ch), None) if ch.is_ascii_uppercase() && ch < 'Z' => Some(char::from(ch as u8 + 1).to_string()),
        _ => None,
    };
    match letter {
        Some(l) if !names.contains(&l.as_str()) => l,
        _ => next_number(names.iter().copied()),
    }
}

/// An element as agents read it: its fields (what it points at by GUID) plus its `id`, its `guid` and derived values.
pub fn element_json(m: &Model, id: Id) -> Value {
    element_json_with(m, id, &crate::rooms::Rooms::new(m))
}

/// [`element_json`], a room's boundary found among `rooms`: what one look at many elements shares.
pub fn element_json_with(m: &Model, id: Id, rooms: &crate::rooms::Rooms) -> Value {
    let Some(e) = m.elements.get(id) else { return Value::Null };
    let mut extra = Map::new();
    extra.insert("id".into(), json!(id));
    extra.insert("guid".into(), json!(m.guid(id)));
    // Room Bounding, which a file leaves out while it is on.
    if let Element::Wall(Wall { room_bounding, .. })
    | Element::Column(Column { room_bounding, .. })
    | Element::StructuralColumn(Column { room_bounding, .. }) = e
    {
        extra.insert("room_bounding".into(), json!(room_bounding));
    }
    // Its family's OmniClass number and title, where it has one.
    if let Some(o) = e.family().and_then(|(f, _)| m.families.get(f)).and_then(|f| f.omniclass.as_ref()) {
        extra.insert("omniclass".into(), json!(o));
    }
    if m.is_pinned(id) {
        extra.insert("pinned".into(), json!(true));
    }
    // A ramp, a door or a room held to the project's building code: in short, and each finding (a stair's are below).
    if matches!(e, Element::Ramp(_) | Element::Door(_) | Element::Room(_)) {
        let outside = crate::codes::findings(m, id, e);
        let said = match outside.len() {
            0 => "Inside the rules".to_string(),
            1 => "Outside 1 rule".to_string(),
            n => format!("Outside {n} rules"),
        };
        extra.insert("code_check".into(), json!(said));
        if !outside.is_empty() {
            extra.insert("code_findings".into(), json!(outside));
        }
    }
    // Its type's and its family's GUIDs, beside their names; a framed wall's framing type's too.
    e.clone().lib_refs_mut(&mut |kind, name| {
        let key = match kind {
            LibKind::Type(c) if c == "framing" => "framing_guid",
            LibKind::Type(_) => "type_guid",
            LibKind::Family => "family_guid",
            _ => return,
        };
        if let Some(g) = m.library.guid(kind, name) {
            extra.insert(key.into(), json!(g));
        }
    });
    // The room a component is in, as Revit's Room parameter (`Rooms::component`: its family's room calculation point, else its
    // insertion point, in a room's volume): by GUID, with its number and name for schedules and tags; left out outside every room.
    if let Element::Component(c) = e
        && let Some(id) = rooms.component(c)
        && let Some(Element::Room(r)) = m.elements.get(id)
    {
        extra.insert("room".into(), json!(m.guid(id)));
        extra.insert("room_number".into(), json!(r.number));
        extra.insert("room_name".into(), json!(r.name));
    }
    // What a board's circuits load: worked out from them, never saved.
    if let Some(t) = crate::electrical::board_totals(m, id) {
        extra.insert("installed_va".into(), json!(t.installed_va));
        extra.insert("demand_va".into(), json!(t.demand_va));
        if let Some(a) = t.current_a {
            extra.insert("current_a".into(), json!(a));
        }
    }
    // A distribution board's data, by the names of Revit's parameters, which schedules and agents read it by.
    if let Element::Component(Component { panel: Some(p), .. }) = e {
        if let Some(d) = &p.distribution {
            extra.insert("distribution_system".into(), json!(d));
        }
        if let Some(a) = p.mains {
            extra.insert("mains".into(), json!(a));
        }
        if let Some(n) = p.slots {
            extra.insert("slots".into(), json!(n));
        }
        if let Some(g) = p.supply_from {
            extra.insert("supply_from".into(), json!(g));
        }
    }
    match e {
        Element::Image(im) => {
            if let Some(p) = m.images.get(&im.picture) {
                let (w, h) = p.size();
                extra.insert("source".into(), json!(p.name()));
                extra.insert("size".into(), json!([w, h]));
            }
            extra.insert("height".into(), json!(im.height(m)));
            if let Some([w, h]) = im.paper(m) {
                extra.insert("paper".into(), json!(format!("{} × {} mm", w.round(), h.round())));
                extra.insert("scale".into(), json!((im.width / w * 100.0).round() / 100.0));
            }
            if let Some(missing) = m.pdfs.get(&im.picture).map(|d| d.missing_fonts()).filter(|f| !f.is_empty()) {
                extra.insert("missing_fonts".into(), json!(missing.join(", ")));
            }
            if let Some(path) = &im.path {
                extra.insert("linked".into(), json!(path));
            }
        }
        // An annotation's view, by the sheet's number or the view's name: how `elements` says where it is.
        Element::Annotation(a) => {
            if let Some(sh) = m.sheet(a.view) {
                extra.insert("sheet".into(), json!(sh.number));
            } else if let Some(name) = m.view_name(a.view) {
                extra.insert("view_name".into(), json!(name));
            }
            if let Some(f) = m.families.get(&a.family) {
                extra.insert("scale_with_view".into(), json!(f.scale_with_view));
                extra.insert("text_upright".into(), json!(f.text_upright));
                extra.insert("text_rotates".into(), json!(f.text_rotates));
                if let Ok(values) = f.values(&a.type_name, &a.params)
                    && let Ok(Some([lo, hi])) = crate::family::annotation::bounds(f, &values)
                {
                    let size = P2(hi.0 - lo.0, hi.1 - lo.1);
                    extra.insert("size".into(), json!([size.0, size.1]));
                    let sheet = m.sheet(a.view).is_some();
                    let k = if sheet || !f.scale_with_view { 1.0 } else { graphics::scale_of(m, a.view) };
                    extra.insert("size_model".into(), json!([size.0 * k, size.1 * k]));
                }
            }
        }
        Element::CadImport(ci) => {
            if let Some(cad) = m.cads.get(&ci.cad) {
                extra.insert("source".into(), json!(cad.source()));
                extra.insert("entities".into(), json!(cad.dxf().entities.len()));
                extra.insert("layers".into(), json!(cad.dxf().layers.len()));
                extra.insert("unit".into(), json!(cad.dxf().unit));
                if let Some(path) = cad.path() {
                    extra.insert("linked".into(), json!(path));
                }
            }
            if let Some(b) = m.cad_box(id) {
                extra.insert("extents".into(), json!(b));
            }
        }
        Element::PropertyLine(pl) => {
            extra.insert("area_m2".into(), json!(m2(geom::area(&pl.points).abs())));
            extra.insert("perimeter_m".into(), json!((geom::perimeter(&pl.points) / 10.0).round() / 100.0));
            // From north on the map, where the project lies on one turned.
            let rotation = m.georeference.as_ref().map_or(0.0, |g| g.rotation);
            let segments: Vec<Value> = geom::ring_edges(&pl.points)
                .map(|(a, b)| {
                    let (bearing, azimuth) = crate::site::bearing(a, b, rotation);
                    json!({"from": a, "to": b, "length": hundredth(a.dist(b)), "bearing": bearing, "azimuth": azimuth})
                })
                .collect();
            extra.insert("segments".into(), json!(segments));
        }
        Element::Toposolid(t) => {
            let (lo, hi) = m.toposolid_range(t);
            let thickness = m.toposolid_thickness(t);
            extra.insert("area_m2".into(), json!(m2(geom::area(&t.boundary).abs())));
            extra.insert("volume_m3".into(), json!((m.toposolid_volume(t) / 1e6).round() / 1e3));
            extra.insert("top".into(), json!([hundredth(lo), hundredth(hi)]));
            extra.insert("bottom".into(), json!([hundredth(lo - thickness), hundredth(hi - thickness)]));
            extra.insert("thickness".into(), json!(thickness));
            extra.insert("interval".into(), json!(t.interval));
            // Where its top's model pattern starts and how far it's turned: shown at their defaults too, to be set by modify.
            extra.insert("pattern_origin".into(), json!(t.pattern_origin));
            extra.insert("pattern_angle".into(), json!(t.pattern_angle));
        }
        Element::RoomSeparator(rs) => {
            extra.insert("length".into(), json!(hundredth(rs.start.dist(rs.end))));
        }
        Element::Rebar(rb) => {
            let length = rebar::length(&rb.path);
            extra.insert("length".into(), json!(hundredth(length)));
            extra.insert("weight_kg".into(), json!((rebar::weight_kg(rb.diameter, length) * 1000.0).round() / 1000.0));
            // Its mark among its host's bars, its host's mark, and its shape (`steel.rs`).
            for (key, value) in crate::steel::describe(m, rooms.takeoff(), id, rb) {
                extra.insert(key.into(), value);
            }
        }
        Element::PointCloud(pc) => {
            if let Some(cloud) = m.clouds.get(&pc.cloud) {
                extra.insert("points".into(), json!(cloud.len()));
                extra.insert("source".into(), json!(cloud.source()));
                if !cloud.stations().is_empty() {
                    extra.insert("stations".into(), json!(cloud.stations()));
                }
            }
        }
        Element::Wall(w) => {
            let axis = Axis::of(w);
            extra.insert("length".into(), json!(hundredth(axis.length() * 1e4) / 1e4));
            extra.insert("height".into(), json!(hundredth(m.top_z(w) - m.base_z(w))));
            extra.insert("thickness".into(), json!(m.thickness(w)));
            // Whether its type is a curtain wall's, worked out for agents and plugins: read, never saved, never modified.
            extra.insert("curtain_wall".into(), json!(m.types.wall.get(&w.type_name).is_some_and(|t| t.curtain.is_some())));
            if let Some(r) = axis.radius() {
                extra.insert("radius".into(), json!(hundredth(r)));
            }
            planar_quantities(m, id, &mut extra);
        }
        Element::Door(o) | Element::Window(o) => {
            if let (Some(t), Some(w)) = (m.opening_type(e), m.wall(o.host)) {
                extra.insert("width".into(), json!(t.width));
                extra.insert("height".into(), json!(t.height));
                if let Some(op) = t.operation {
                    extra.insert("operation".into(), json!(op.name()));
                }
                extra.insert("level".into(), json!(w.level));
                extra.insert("at".into(), json!(m.anchor(id)));
                // Of a family: every parameter's value, worked out. A door or a window of a project type has none: its
                // Opening Area is the rectangle of its Width and Height.
                let mut values = o
                    .family
                    .as_ref()
                    .and_then(|n| m.families.get(n))
                    .and_then(|f| f.values_in(&o.type_name, &o.params, m.thickness(w)).ok());
                let area = values
                    .as_ref()
                    .and_then(|v| v.get(crate::family::OPENING_AREA))
                    .and_then(|v| match v {
                        crate::family::Val::Number(x) => Some(*x),
                        _ => None,
                    })
                    .unwrap_or(t.width * t.height);
                values.get_or_insert_with(BTreeMap::new).insert(crate::family::OPENING_AREA.to_string(), crate::family::Val::Number(area));
                extra.insert("values".into(), values_json(values.unwrap_or_default()));
            }
        }
        Element::Dimension(d) => {
            extra.insert("values".into(), json!(m.dimension_values(d).into_iter().map(hundredth).collect::<Vec<_>>()));
            extra.insert("labels".into(), json!(m.dimension_labels(d)));
        }
        // Every parameter's value, worked out, and how high it reaches over its base.
        Element::Component(cp) => {
            if let Some(v) = m.families.get(&cp.family).and_then(|f| f.values(&cp.type_name, &cp.params).ok()) {
                extra.insert("values".into(), values_json(v));
            }
            // What it draws and where it joins a system, as its family's connectors say for its type, placed where it
            // stands: none for a family with none.
            let cs = m.component_connectors(cp);
            if !cs.is_empty() {
                extra.insert("connectors".into(), Value::Array(cs.iter().map(connector_json).collect()));
            }
            let base = m.elevation(cp.level) + cp.offset;
            let top = m.component_pieces(cp).iter().map(|p| p.top).fold(base, f64::max);
            extra.insert("height".into(), json!(hundredth(top - base)));
            // Its work plane, as Properties shows it, and its Offset from Host: on a level, its height over it.
            extra.insert("work_plane".into(), json!(m.work_plane_name(cp)));
            extra.insert("offset_from_host".into(), json!(cp.host.map_or(cp.offset, |h| h.offset)));
            // What it is hosted on, a face's element or a reference plane (Revit's Host); none on a level.
            if let Some(h) = cp.host {
                extra.insert("host_element".into(), json!(h.host.guid()));
            }
            shared_at(m, &mut extra, cp.at, base);
        }
        Element::Column(col) | Element::StructuralColumn(col) | Element::Footing(col) => {
            let (bottom, top) = m.column_span(e);
            extra.insert("height".into(), json!(top - bottom));
            shared_at(m, &mut extra, col.at, bottom);
            if let Some(t) = m.column_type(e) {
                extra.insert("width".into(), json!(t.width));
                extra.insert("depth".into(), json!(t.depth));
                extra.insert("round".into(), json!(t.round));
                if let Some(pr) = &t.profile {
                    steel_take_off(&mut extra, pr, (t.width, t.depth), top - bottom, true);
                }
            }
        }
        // Its section, how long it runs along its axis, and the heights of its centre line's ends.
        crate::model::run_arm!(_) => {
            if let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) {
                extra.insert("width".into(), json!(t.width));
                extra.insert("depth".into(), json!(t.depth));
                extra.insert("round".into(), json!(t.round));
                extra.insert("length".into(), json!(hundredth(g.length())));
                extra.insert("axis".into(), json!([g.a, g.b].map(|p| p.map(hundredth))));
                if let Some(pr) = &t.profile {
                    // shortcut: a beam of no material is weighed as steel too, until materials carry a density.
                    let steel = t.material.is_empty() || t.material == m.language.word("Metal");
                    steel_take_off(&mut extra, pr, (t.width, t.depth), g.length(), steel);
                }
            }
        }
        Element::Stair(st) => {
            let (n, each, length) = m.flight(st);
            let (bottom, top) = m.stair_span(st);
            extra.insert("height".into(), json!(top - bottom));
            extra.insert("risers".into(), json!(n));
            extra.insert("riser_height".into(), json!(hundredth(each)));
            extra.insert("length".into(), json!(length));
            // Where it is outside the project's building code, in words: a sign for whoever reads its properties.
            // Whether it stands on each level on its way (always said, so a front end can switch it); and its storeys.
            extra.insert("multistorey".into(), json!(st.multistorey));
            // Its location line and how far it stands from it, said when they are the usual ones too.
            extra.insert("line".into(), json!(st.line));
            extra.insert("offset".into(), json!(st.offset));
            extra.insert("base_offset".into(), json!(st.base_offset));
            extra.insert("top_offset".into(), json!(st.top_offset));
            extra.insert("lock_going".into(), json!(st.lock_going));
            if st.multistorey {
                let storeys: Vec<Value> = (m.storeys(st).into_iter())
                    .map(|(level, base, rise)| {
                        let (n, each, _) = m.flight_of(st, rise);
                        json!({"level": level, "elevation": base, "risers": n, "riser_height": hundredth(each)})
                    })
                    .collect();
                extra.insert("storeys".into(), json!(storeys));
            }
            // In short, and each finding of its own: a front end lists them.
            let outside = crate::codes::stair_findings(m, st);
            let said = match outside.len() {
                0 => "Inside the rules".to_string(),
                1 => "Outside 1 rule".to_string(),
                n => format!("Outside {n} rules"),
            };
            extra.insert("code_check".into(), json!(said));
            if !outside.is_empty() {
                extra.insert("code_findings".into(), json!(outside));
            }
            runs(&mut extra, &stairs::stair(m, st));
        }
        Element::Ramp(r) => {
            let (bottom, top) = m.span(r.level, 0.0, r.top_level, r.height);
            let l = stairs::ramp(m, r);
            let height = if r.path.is_empty() { top - bottom } else { crate::ramps::path_rise(r) };
            extra.insert("height".into(), json!(hundredth(height)));
            let flights: Vec<Value> = crate::ramps::pieces(m, r)
                .iter()
                .map(|p| {
                    json!({"landing": p.landing, "length": hundredth(p.length()), "rise": hundredth((p.z.1 - p.z.0).abs()),
                           "slope": hundredth(p.slope()), "segment": p.seg})
                })
                .collect();
            extra.insert("pieces".into(), json!(flights));
            extra.insert("length".into(), json!(hundredth(l.runs.iter().map(|r| r.length).sum())));
            runs(&mut extra, &l);
        }
        Element::Railing(rl) => {
            // Its line as drawn (a stair's side, a path), a straight run one line: not the points its heights are found at.
            let path: Vec<P2> = stairs::railing_plan(m, rl).into_iter().map(micron).collect();
            extra.insert("path".into(), json!(path));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("height".into(), json!(m.types.railing.get(&rl.type_name).map(crate::railings::height)));
            extra.insert(
                "followed".into(),
                json!(crate::railings::hosts(rl).into_iter().filter_map(|g| m.elements.id(g)).collect::<Vec<_>>()),
            );
        }
        Element::Roof(r) => {
            let faces = m.roof_faces(r).unwrap_or_default();
            let ridge = faces
                .iter()
                .flat_map(|(loops, p)| loops.iter().flatten().map(|q| p.at(*q)))
                .fold(m.elevation(r.level) + r.offset, f64::max);
            let outline = m.roof_outline(r);
            extra.insert("ridge".into(), json!(hundredth(ridge)));
            // Its framing type's name, its own or its type's.
            extra.insert("framing".into(), json!(m.roof_framing(r)));
            extra.insert("thickness".into(), json!(m.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness)));
            planar_quantities(m, id, &mut extra);
            extra.insert("outline".into(), json!(outline.into_iter().map(micron).collect::<Vec<_>>()));
        }
        Element::Sheet(sh) => {
            // Which title block it's drawn with, the built-in one ("") too, which the file leaves out.
            extra.insert("title_block".into(), json!(sh.title_block));
            extra.insert("orientation".into(), json!(sh.orientation));
            extra.insert("paper".into(), json!(sh.paper()));
            // What its title block's fields say, filled in; and which of them are its own to give.
            extra.insert("title_values".into(), json!(sheet::title_values(m, id)));
            if let Some((name, tb)) = m.title_block_of(sh) {
                // Named by none, drawn with the one that lists its paper.
                if sh.title_block.is_empty() {
                    extra.insert("title_block_by_size".into(), json!(name));
                }
                let own: Vec<&str> =
                    tb.fields.iter().filter(|f| f.scope == crate::titleblock::Scope::Sheet).map(|f| f.key.as_str()).collect();
                extra.insert("sheet_fields".into(), json!(own));
            }
            let on: Vec<Id> =
                m.elements.iter().filter(|(_, e)| matches!(e, Element::Viewport(v) if m.same(v.sheet, id))).map(|(id, _)| *id).collect();
            extra.insert("viewports".into(), json!(on));
        }
        Element::Viewport(v) => {
            extra.insert("title".into(), json!(m.view_name(v.view)));
            extra.insert("size".into(), json!(sheet::size(m, v.view, v.scale)));
            extra.insert("follow_scale".into(), json!(v.follow_scale));
        }
        Element::Section(v) => {
            let l = v.looking();
            extra.insert("length".into(), json!(v.start.dist(v.end)));
            // `+ 0.0`: no `-0`.
            extra.insert("looking".into(), json!([l.0 + 0.0, l.1 + 0.0]));
            // Its near clip, which a file leaves out at 0: said as 0. Its far clip is its own field, null when none.
            extra.insert("near".into(), json!(v.near.unwrap_or(0.0)));
            extra.insert(
                "type".into(),
                json!(v.type_name.clone().or_else(|| crate::headings::default_section_type(&m.section_types).cloned())),
            );
            extra.insert("number".into(), json!(v.number));
            extra.insert("heading_text".into(), json!(m.section_heading_text(v)));
        }
        Element::Elevation(v) => {
            let l = v.looking();
            extra.insert("length".into(), json!(v.start.dist(v.end)));
            extra.insert("looking".into(), json!([l.0 + 0.0, l.1 + 0.0]));
            // Its near clip, which a file leaves out at 0: said as 0. Its far clip is its own field, null when none.
            extra.insert("near".into(), json!(v.near.unwrap_or(0.0)));
            extra.insert(
                "type".into(),
                json!(v.type_name.clone().or_else(|| crate::headings::default_elevation_type(&m.elevation_types).cloned())),
            );
            extra.insert("number".into(), json!(v.number));
            extra.insert("heading_text".into(), json!(m.elevation_heading_text(v)));
        }
        Element::DetailView(v) => {
            extra.insert("kind".into(), json!("detail"));
            extra.insert("parent".into(), json!(v.parent));
            extra.insert("parent_id".into(), json!(m.elements.id(v.parent)));
            extra.insert("parent_name".into(), json!(m.elements.id(v.parent).and_then(|p| m.view_name(p))));
            extra.insert("number".into(), json!(v.number));
            extra.insert("region".into(), json!(v.region));
            extra.insert("scale".into(), json!(v.scale));
            extra.insert("mark".into(), json!(v.mark));
        }
        Element::Tag(t) => {
            extra.insert("text".into(), json!(m.tag_text_with(t, rooms)));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("at".into(), json!(m.anchor(t.host).map(|a| a + t.offset)));
        }
        // Areas less the openings and shafts through them.
        Element::Floor(f) => {
            planar_quantities(m, id, &mut extra);
            extra.insert("thickness".into(), json!(m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness)));
            // Its framing type's name, its own or its type's.
            extra.insert("framing".into(), json!(m.floor_framing(f)));
            // How high its top is, at its lowest and its highest, its shape's points too.
            extra.insert("top".into(), top_range(m, f));
            // Where its top's model pattern starts and how far it's turned: shown at their defaults too, to be set by modify.
            extra.insert("pattern_origin".into(), json!(f.pattern_origin));
            extra.insert("pattern_angle".into(), json!(f.pattern_angle));
            // The room it follows, when it is a room's own.
            if let Some((room, _)) = m.finish_of(id) {
                extra.insert("room".into(), json!(room));
            }
        }
        Element::Ceiling(cl) => {
            planar_quantities(m, id, &mut extra);
            if let Some(t) = m.types.ceiling.get(&cl.type_name) {
                extra.insert("thickness".into(), json!(t.thickness));
                extra.insert("grid".into(), json!(t.grid));
            }
            if let Some((room, _)) = m.finish_of(id) {
                extra.insert("room".into(), json!(room));
            }
        }
        Element::Shaft(sh) => {
            let (bottom, top) = m.span(sh.level, sh.base_offset, sh.top_level, sh.height);
            extra.insert("height".into(), json!(top - bottom));
            extra.insert("area_m2".into(), json!(m2(geom::area(&sh.boundary).abs())));
        }
        Element::Mass(ms) => {
            let (area, height, volume) = mass_size(m, ms);
            extra.insert("area_m2".into(), json!(area));
            extra.insert("height".into(), json!(height));
            extra.insert("volume_m3".into(), json!(volume));
            let gross: f64 = m.mass_slices(ms).iter().map(|(_, z, _)| geom::area(&m.mass_outline(ms, *z)).abs()).sum();
            extra.insert("gross_floor_area_m2".into(), json!(m2(gross)));
            extra.insert("levels".into(), json!(m.mass_slices(ms).iter().map(|(l, _, _)| *l).collect::<Vec<Id>>()));
        }
        Element::Room(r) => {
            let bound = rooms.bound(r, m.room_area);
            if let Err(Unbound::Shared(other)) = bound {
                extra.insert("shares_space_with".into(), json!(other));
            }
            let region = bound.ok();
            extra.insert("enclosed".into(), json!(region.is_some()));
            extra.insert("area_m2".into(), json!(region.as_ref().map_or(0.0, |g| m2(g.area()))));
            extra.insert("perimeter_m".into(), json!(region.as_ref().map_or(0.0, |g| (g.perimeter() / 10.0).round() / 100.0)));
            let height = m.room_height(r);
            extra.insert("unbounded_height".into(), json!(height));
            extra.insert("volume_m3".into(), json!(region.as_ref().map_or(0.0, |g| (g.area() * height / 1e7).round() / 100.0)));
        }
        Element::Text(n) => {
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("size".into(), json!(m.text_types.get(&n.type_name).map(|t| t.size)));
        }
        Element::Table(t) => {
            let sh = crate::table::shown(m, t);
            let (w, h) = crate::table::size(m, t);
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("kind".into(), json!(t.kind.category()));
            extra.insert("size".into(), json!([w, h]));
            extra.insert("columns".into(), json!(sh.headings));
            extra.insert("rows".into(), json!(sh.rows));
        }
        Element::NorthArrow(_) => {
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::DetailGroup(_) | Element::ModelGroup(_) => {
            extra.insert("member_ids".into(), json!(crate::groups::members(m, id)));
            extra.insert(
                "excluded".into(),
                json!(crate::groups::instance(e).map_or(0, |i| i.members.iter().filter(|s| s.excluded).count())),
            );
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::RepeatingDetail(r) => {
            extra.insert("count".into(), json!(r.places().map_or(0, |v| v.len())));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::FilledRegion(r) => {
            let area = sketch::solve(&r.sketch).map_or(0.0, |p| p.area());
            extra.insert("area_m2".into(), json!(m2(area)));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("pattern_origin".into(), json!(r.pattern_origin));
            extra.insert("pattern_angle".into(), json!(r.pattern_angle));
        }
        Element::DetailLine(l) => {
            let length = l.curve.length();
            extra.insert("shape".into(), json!(l.curve.kind()));
            extra.insert("length".into(), json!(hundredth(length)));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Spot(sp) if sp.slope => {
            let read = m.spot_slope(sp);
            extra.insert("slope".into(), json!(read.map(|(f, _)| hundredth(f))));
            extra.insert("toward".into(), json!(read.and_then(|(_, d)| d).map(|d| [hundredth(d.0), hundredth(d.1)])));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Spot(sp) if sp.coordinate => {
            let read = m.spot_coordinate_reads(sp);
            extra.insert("east".into(), json!(read.map(|r| hundredth(r.east))));
            extra.insert("north".into(), json!(read.map(|r| hundredth(r.north))));
            extra.insert("elevation".into(), json!(read.and_then(|r| r.elevation).map(hundredth)));
            extra.insert("text".into(), json!(m.spot_coordinate_text(sp)));
            extra.insert(
                "type".into(),
                json!(sp.type_name.clone().or_else(|| crate::spots::default_type(&m.spot_coordinate_types, sp.origin).cloned())),
            );
            extra.insert("leader".into(), json!(sp.leader));
            extra.insert("shoulder".into(), json!(sp.shoulder));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Spot(sp) => {
            extra.insert("elevation".into(), json!(m.spot_reads(sp).map(hundredth)));
            extra.insert("text".into(), json!(m.elevation_text(sp)));
            extra.insert("heading_text".into(), json!(m.spot_heading_text(sp)));
            extra.insert(
                "type".into(),
                json!(sp.type_name.clone().or_else(|| crate::elevation_types::default_spot_type(&m.spot_elevation_types).cloned())),
            );
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Link(l) => {
            extra.insert("loaded".into(), json!(m.loaded.contains_key(&l.path)));
            extra.insert("elements".into(), json!(m.loaded.get(&l.path).map(|o| o.elements.len())));
        }
        // Its Computation Height, which its JSON leaves out at the usual 1200 mm.
        Element::Level(l) => {
            extra.insert("computation_height".into(), json!(l.computation_height));
            extra.insert("elevation_shown".into(), json!(hundredth(m.level_shown(l))));
            extra.insert("elevation_text".into(), json!(m.level_elevation_text(l)));
            extra.insert("heading_text".into(), json!(m.level_heading_text(l)));
            extra.insert(
                "type".into(),
                json!(l.type_name.clone().or_else(|| crate::elevation_types::default_level_type(&m.level_types).cloned())),
            );
        }
        Element::Dimension3D(d) => {
            extra.insert("length".into(), json!(hundredth(crate::dims3d::length(d))));
        }
        Element::Circuit(c) => {
            extra.insert("panel_id".into(), json!(m.elements.id(c.panel)));
            extra.insert("device_ids".into(), json!(c.devices.iter().filter_map(|g| m.elements.id(*g)).collect::<Vec<Id>>()));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("demand_factor".into(), json!(c.demand_factor));
            if let Ok((name, v)) = crate::electrical::circuit_voltage(m, c) {
                extra.insert("voltage_name".into(), json!(name));
                extra.insert("voltage_v".into(), json!(v.nominal));
            }
            if let Some(t) = crate::electrical::circuit_totals(m, c) {
                extra.insert("installed_va".into(), json!(t.installed_va));
                extra.insert("demand_va".into(), json!(t.demand_va));
                extra.insert("current_a".into(), json!(t.current_a));
                extra.insert("pole_va".into(), json!(t.pole_va));
            }
        }
        Element::PanelSchedule(ps) => {
            if let Some(b) = m.elements.id(ps.panel) {
                extra.insert("panel_id".into(), json!(b));
                extra.insert("slots".into(), json!(crate::electrical::slot_count(m, b)));
            }
        }
        Element::RebarDetail(rd) => {
            if let Some(h) = m.elements.id(rd.host) {
                extra.insert("host_id".into(), json!(h));
            }
        }
        Element::FramingMember(mb) => {
            extra.insert("kind".into(), json!("framing"));
            extra.insert("key".into(), json!(mb.key));
            extra.insert("role".into(), json!(mb.role.name()));
            extra.insert("host".into(), json!(mb.host));
            extra.insert("system".into(), json!(mb.system));
            extra.insert("section".into(), json!(mb.section()));
            extra.insert("plies".into(), json!(mb.plies));
            extra.insert("width".into(), json!(mb.width));
            extra.insert("depth".into(), json!(mb.depth));
            extra.insert("length".into(), json!((mb.length() * 1000.0).round() / 1000.0));
            extra.insert("volume_m3".into(), json!((mb.volume() / 1e9 * 1e6).round() / 1e6));
            extra.insert("mass_kg".into(), json!(mb.mass().map(|x| (x * 1000.0).round() / 1000.0)));
            extra.insert("material".into(), json!(mb.material));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("start".into(), json!(mb.start));
            extra.insert("end".into(), json!(mb.end));
            // What it frames, by its type: a wall's, a floor's or a roof's.
            let host = mb.host.and_then(|h| m.elements.get(h));
            let host_type = host.map(|h| match h {
                Element::Wall(w) => w.type_name.clone(),
                Element::Floor(f) => f.type_name.clone(),
                Element::Roof(r) => r.type_name.clone(),
                _ => String::new(),
            });
            extra.insert("host_type".into(), json!(host_type));
        }
        Element::FramingSystem(sys) => {
            extra.insert("kind".into(), json!(sys.kind.name()));
            extra.insert("type".into(), json!(sys.type_name));
            extra.insert("name".into(), json!(sys.name));
            extra.insert("host".into(), json!(sys.host));
            extra.insert("path".into(), json!(sys.path));
            extra.insert("at".into(), json!(sys.at));
            extra.insert("rule".into(), json!(sys.rule));
            extra.insert("members".into(), json!(sys.members));
            extra.insert("count".into(), json!(sys.members.len()));
            extra.insert("mass_kg".into(), json!(m.framing_system_mass(m.guid(id)).map(|x| (x * 1000.0).round() / 1000.0)));
        }
        Element::Grid(_)
        | Element::RefPlane(_)
        | Element::Schedule(_)
        | Element::View3D(_)
        | Element::PlanView(_)
        | Element::ProjectInfo(_) => {}
    }
    // What a member comes to in concrete and in formwork, where it has them (`quantities`).
    extra.extend(crate::quantities::fields(m, rooms, id, e).into_iter().map(|(k, v)| (k.to_string(), v)));
    let mut v = serde_json::to_value(e).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.extend(extra);
    }
    v
}

// ---------- files and history ----------
