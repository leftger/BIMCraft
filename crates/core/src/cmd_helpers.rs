//! Reading a command's JSON parameters: the numbers, points, ids and text a command asks for, and the error a
//! bad one returns. Every command reads its parameters through these. They live outside the command set because
//! the model and the capture crate read them too, and because the command set is one module this crate can hand
//! to a crate of its own.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::geom::P2;
use crate::model::{Element, Guid, Id, Key, MAX_COORD, MAX_POINTS, MAX_TEXT, Model};

// ---------- parameters ----------

/// The longest an error message is, in characters: a message that repeats what it was given (a list of a hundred thousand ids)
/// is cut, and says by how much.
const MAX_MESSAGE: usize = 2000;

pub fn bad(cmd: &str, msg: impl std::fmt::Display) -> String {
    let text = format!("{cmd}: {msg}");
    match text.char_indices().nth(MAX_MESSAGE) {
        Some((cut, _)) => format!("{}… ({} more characters)", &text[..cut], text[cut..].chars().count()),
        None => text,
    }
}

pub(crate) fn absent(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null))
}

/// `[x, y]` in mm, finite and within the model's limits.
pub(crate) fn point(v: &Value) -> Option<P2> {
    let p = match v.as_array()?.as_slice() {
        [x, y] => P2(x.as_f64()?, y.as_f64()?),
        _ => return None,
    };
    (p.is_finite() && p.0.abs() <= MAX_COORD && p.1.abs() <= MAX_COORD).then_some(p)
}

pub fn point_opt(c: &str, p: &Value, key: &str) -> Result<Option<P2>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => point(v).map(Some).ok_or_else(|| bad(c, format!("`{key}` must be a point [x, y] in mm, got {v}"))),
        None => Ok(None),
    }
}

pub(crate) fn point_req(c: &str, p: &Value, key: &str) -> Result<P2, String> {
    point_opt(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` [x, y] is required")))
}

pub(crate) fn points(c: &str, p: &Value, key: &str) -> Result<Vec<P2>, String> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad(c, format!("`{key}` [[x, y], …] is required")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`{key}` has more than {MAX_POINTS} points")));
    }
    a.iter().map(|v| point(v).ok_or_else(|| bad(c, format!("`{key}`: {v} is not a point [x, y] in mm")))).collect()
}

/// `[x, y, z]` in mm, finite and within the model's limits.
pub(crate) fn point3(v: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = v.as_array()?.as_slice() else { return None };
    let p = [x.as_f64()?, y.as_f64()?, z.as_f64()?];
    p.iter().all(|c| c.is_finite() && c.abs() <= MAX_COORD).then_some(p)
}

pub(crate) fn points3(c: &str, p: &Value, key: &str) -> Result<Vec<[f64; 3]>, String> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad(c, format!("`{key}` [[x, y, z], …] is required")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`{key}` has more than {MAX_POINTS} points")));
    }
    a.iter().map(|v| point3(v).ok_or_else(|| bad(c, format!("`{key}`: {v} is not a point [x, y, z] in mm")))).collect()
}

pub fn num(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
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
pub(crate) fn angle_param(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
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
pub fn flag_or(c: &str, p: &Value, key: &str, or: bool) -> Result<bool, String> {
    if absent(p.get(key)) { Ok(or) } else { flag(c, p, key) }
}

pub fn string(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= MAX_TEXT => Ok(Some(s.clone())),
        Some(v) => Err(bad(c, format!("`{key}` must be text of at most {MAX_TEXT} characters, got {v}"))),
        None => Ok(None),
    }
}

/// How a door or a window opens, by its name; blank, not said.
pub(crate) fn operation(c: &str, name: &str) -> Result<Option<crate::model::Operation>, String> {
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
pub(crate) fn ids_param_with_limit(c: &str, m: &Model, p: &Value, limit: usize) -> Result<Vec<Id>, String> {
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
pub fn id_opt(c: &str, p: &Value, key: &str) -> Result<Option<Guid>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => {
            serde_json::from_value(v.clone()).map(Some).map_err(|_| bad(c, format!("`{key}` must be an element id or GUID, got {v}")))
        }
        None => Ok(None),
    }
}

pub(crate) fn count_opt(c: &str, p: &Value, key: &str, default: usize) -> Result<usize, String> {
    match p.get(key) {
        v if absent(v) => Ok(default),
        Some(v) => {
            v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad(c, format!("`{key}` must be a whole number, got {v}")))
        }
        None => Ok(default),
    }
}

/// `level` by name, id or GUID, as its GUID; the lowest level when not given. A plan view of a level names the level too.
pub fn level_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<Guid, String> {
    plan_param(c, m, p, key).map(|(level, _)| level)
}

/// The plan `key` names, by name, id or GUID: a level's own plan (the lowest level's when not given), or a plan view of one. It
/// gives the level's GUID, and the plan view's when it is one: what an annotation says it is in.
pub(crate) fn plan_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<(Guid, Option<Guid>), String> {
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
pub(crate) fn annotation_plan_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<(Guid, Option<Guid>), String> {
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
pub(crate) fn ceiling_param(c: &str, m: &Model, p: &Value, view: impl Key) -> Result<bool, String> {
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
pub fn type_param(c: &str, p: &Value, m: &Model, category: &str) -> Result<String, String> {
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

// The rest of what the command set lends other crates, until it has a crate of its own.
pub use crate::commands::{Motion, lift, mesh_colours, mesh_forms, mesh_origin, micron, only, relocate};
