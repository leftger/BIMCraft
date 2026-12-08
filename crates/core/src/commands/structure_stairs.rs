#[allow(unused_imports)]
use super::*;

pub(super) fn strip_footing(s: &mut Session, p: &Value) -> R {
    chain(s, p, "stripfooting")
}

pub(super) fn pipe(s: &mut Session, p: &Value) -> R {
    chain(s, p, "pipe")
}

pub(super) fn duct(s: &mut Session, p: &Value) -> R {
    chain(s, p, "duct")
}

pub(super) fn conduit(s: &mut Session, p: &Value) -> R {
    chain(s, p, "conduit")
}

pub(super) fn cable_tray(s: &mut Session, p: &Value) -> R {
    chain(s, p, "cabletray")
}

pub(super) fn wire(s: &mut Session, p: &Value) -> R {
    chain(s, p, "wire")
}

pub(super) fn down_conductor(s: &mut Session, p: &Value) -> R {
    chain(s, p, "downconductor")
}

pub(super) fn ground_conductor(s: &mut Session, p: &Value) -> R {
    chain(s, p, "groundconductor")
}

pub(super) fn cabling(s: &mut Session, p: &Value) -> R {
    chain(s, p, "cable")
}

pub(super) fn chain(s: &mut Session, p: &Value, category: &str) -> R {
    from_catalogue(s, p, category);
    let made = runs_of(&s.model, p, category)?;
    let m = s.model_mut();
    let ids: Vec<Id> = made.into_iter().map(|e| m.insert(e)).collect();
    Ok(json!({"ids": ids}))
}

/// A profiled member's take-off for its JSON (and so its schedule): its section's name, its area (cm²) and, when it is
/// `steel`, its weight per metre (kg/m) and its weight (kg) over `length` mm.
pub(super) fn steel_take_off(
    extra: &mut Map<String, Value>,
    p: &crate::model::Profile,
    (width, depth): (f64, f64),
    length: f64,
    steel: bool,
) {
    let name = if p.name.is_empty() {
        let size = |x: f64| format!("{}", hundredth(x));
        format!("{} {} x {}", p.shape.word(), size(depth), size(width))
    } else {
        p.name.clone()
    };
    let area = p.area(width, depth);
    let per_metre = area * 1e-6 * crate::profiles::STEEL_DENSITY;
    extra.insert("profile".into(), json!(name));
    extra.insert("section_area_cm2".into(), json!(hundredth(area / 100.0)));
    if steel {
        extra.insert("weight_kg_m".into(), json!(hundredth(per_metre)));
        extra.insert("weight_kg".into(), json!(hundredth(per_metre * length / 1000.0)));
    }
}

/// A structural column's or a beam's `type` that the project hasn't got and the catalogue has (`IPE 300`): made, under the
/// name it was given, before the elements of it are (a beam's in the library's steel). The command rolls it back with them.
pub(super) fn from_catalogue(s: &mut Session, p: &Value, category: &str) {
    let Some(name) = p.get("type").and_then(Value::as_str) else { return };
    let has = match category {
        "structuralcolumn" => s.model.types.structural_column.contains_key(name),
        "beam" => s.model.types.runs.get("beam").is_some_and(|t| t.contains_key(name)),
        _ => return,
    };
    let Some((width, depth, profile)) = crate::profiles::catalogue(name).filter(|_| !has) else { return };
    let m = s.model_mut();
    if category == "beam" {
        let material = steel_material(&m.language, &m.materials).unwrap_or_default();
        let t = crate::model::RunType { width, depth, round: false, material, profile: Some(profile), clear_section: None };
        m.types.runs.entry("beam".into()).or_default().insert(name.to_string(), t);
    } else {
        m.types.structural_column.insert(name.to_string(), ColumnType { width, depth, round: false, profile: Some(profile) });
    }
}

/// The run category a command makes, if it makes runs (`pipe`, `cable_tray`): `command_of`'s other way.
pub fn run_category_of(command: &str) -> Option<&'static str> {
    crate::model::RUN_CATEGORIES.into_iter().find(|c| command_of(c) == command)
}

/// The command that makes elements of `category`.
pub fn command_of(category: &str) -> &'static str {
    match category {
        "structuralcolumn" => "structural_column",
        "stripfooting" => "strip_footing",
        "beam" => "beam",
        "pipe" => "pipe",
        "duct" => "duct",
        "conduit" => "conduit",
        "cabletray" => "cable_tray",
        "wire" => "wire",
        "downconductor" => "down_conductor",
        "groundconductor" => "ground_conductor",
        "cable" => "cabling",
        "footing" => "footing",
        _ => "column",
    }
}

/// The runs of `category` (a beam, a strip footing) that `p` asks for, one for each segment of its `points`, as the command
/// makes them, not yet in the model: a tool previews what a click would make.
pub fn runs_of(m: &Model, p: &Value, category: &str) -> Result<Vec<Element>, String> {
    let c = command_of(category);
    let mut pts = points(c, p, "points")?;
    if pts.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, category)?;
    let offset = num(c, p, "offset")?.unwrap_or(0.0);
    let end_offset = num(c, p, "end_offset")?;
    if end_offset.is_some() && pts.len() != 2 {
        return Err(bad(c, "`end_offset` is the height of one run's end: give 2 points"));
    }
    let justify = match string(c, p, "justify")? {
        None => crate::runs::default_justify(category),
        Some(n) => serde_json::from_value(Value::String(n.to_lowercase()))
            .map_err(|_| bad(c, format!("`justify` is top, centre or bottom, not `{n}`")))?,
    };
    let system = string(c, p, "system")?.unwrap_or_default();
    pts.windows(2)
        .map(|seg| match seg {
            [a, b] => Element::of_run(
                category,
                crate::model::Run {
                    imported: None,
                    type_name: type_name.clone(),
                    level,
                    start: *a,
                    end: *b,
                    offset,
                    end_offset,
                    justify,
                    join: true,
                    system: system.clone(),
                    params: Default::default(),
                },
            ),
            _ => None,
        })
        .collect::<Option<Vec<Element>>>()
        .ok_or_else(|| bad(c, format!("`{category}` has no runs")))
}

/// The way a stair or a ramp climbs from `start`: toward `end`, else `angle` degrees (east by default).
pub(super) fn climb(c: &str, p: &Value, start: P2) -> Result<f64, String> {
    match (point_opt(c, p, "end")?, num(c, p, "angle")?) {
        (Some(end), _) if end.dist(start) > TOL => Ok(degrees((end.1 - start.1).atan2(end.0 - start.0).to_degrees())),
        (Some(_), _) => Err(bad(c, format!("`end` must be away from `start`: it says which way the {c} climbs"))),
        (None, a) => Ok(a.unwrap_or(0.0)),
    }
}

/// `landings` [{at, turn?}, …], or none.
pub(super) fn landings_param(c: &str, p: &Value) -> Result<Vec<Landing>, String> {
    match p.get("landings") {
        v if absent(v) => Ok(Vec::new()),
        Some(v @ Value::Array(a)) if a.len() <= 100 => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`landings`: {e}"))),
        Some(_) => Err(bad(c, "`landings` is a list of at most 100 landings [{at, turn?}, …]")),
        None => Ok(Vec::new()),
    }
}

pub(super) fn stair(s: &mut Session, p: &Value) -> R {
    let c = "stair";
    let m = &s.model;
    // Drawn by hand, it starts where its first riser is and goes toward its second.
    let sketch: Vec<crate::model::SketchStep> = match p.get("sketch") {
        v if absent(v) => Vec::new(),
        Some(v @ Value::Array(a)) if a.len() <= 1000 => serde_json::from_value(v.clone())
            .map_err(|e| bad(c, format!("`sketch` is [{{riser: [[x,y],[x,y]], outline?: [[x,y],…]}}, …]: {e}")))?,
        _ => return Err(bad(c, "`sketch` is a list of at most 1000 steps [{riser: [[x,y],[x,y]], outline?}, …]")),
    };
    let (start, angle) = match sketch.as_slice() {
        [a, b, ..] => {
            let way = b.mid() - a.mid();
            (micron(a.mid()), degrees(way.1.atan2(way.0).to_degrees()))
        }
        _ => {
            let start = point_req(c, p, "start")?;
            (start, climb(c, p, start)?)
        }
    };
    // Drawn along a path, it climbs the way its first segment goes.
    let path: Vec<crate::model::PathSeg> = match p.get("path") {
        v if absent(v) => Vec::new(),
        Some(v @ Value::Array(a)) if a.len() <= 200 => serde_json::from_value(v.clone())
            .map_err(|e| bad(c, format!("`path` is [{{to: [x,y], landing?, arc?, winders?, width?}}, …]: {e}")))?,
        _ => return Err(bad(c, "`path` is a list of at most 200 segments [{to: [x,y], landing?, arc?, winders?}, …]")),
    };
    let angle = match path.first() {
        Some(first) if first.to.dist(start) > 1e-6 => degrees((first.to - start).1.atan2((first.to - start).0).to_degrees()),
        _ => angle,
    };
    let level = level_param(c, m, p, "level")?;
    let (top_level, height) = top_param(c, m, p, level)?;
    let dim = |key: &str, default: f64| num(c, p, key).map(|v| v.unwrap_or(default));
    let auto = p.get("landings").and_then(Value::as_str) == Some("auto");
    let mut st = Stair {
        type_name: string(c, p, "type")?.unwrap_or_default(),
        params: Default::default(),
        level,
        top_level,
        height,
        start,
        angle,
        width: dim("width", STAIR_WIDTH)?,
        riser: dim("riser", m.stair_rules().riser)?,
        tread: dim("tread", m.stair_rules().going)?,
        landings: if auto { Vec::new() } else { landings_param(c, p)? },
        base_offset: dim("base_offset", 0.0)?,
        top_offset: dim("top_offset", 0.0)?,
        lock_going: match p.get("lock_going") {
            v if absent(v) => true,
            _ => flag(c, p, "lock_going")?,
        },
        unsketched: None,
        line: match p.get("line") {
            v if absent(v) => Default::default(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| bad(c, "`line` is \"left\", \"centre\" or \"right\": the line `start` is on"))?,
            None => Default::default(),
        },
        offset: dim("offset", 0.0)?,
        multistorey: flag(c, p, "multistorey")?,
        edges: match p.get("edges") {
            v if absent(v) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`edges` is [{{landing, normal, by}}, …]: {e}")))?,
            None => Vec::new(),
        },
        path,
        sketch,
        spiral: match p.get("spiral") {
            v if absent(v) => None,
            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`spiral` is {{radius, sweep?}}: {e}")))?),
            None => None,
        },
    };
    if auto {
        let (n, each, _) = m.flight(&st);
        let length = m.stair_rules().landing_length_for(st.width, each, st.tread);
        st.landings = m.stair_rules().landings(n, each).into_iter().map(|l| Landing { length, ..l }).collect();
    }
    let (n, _, length) = m.flight(&st);
    let level = st.level;
    let id = s.model_mut().insert(Element::Stair(st));
    let railings = sides(c, s, p, id, level)?;
    Ok(json!({"id": id, "risers": n, "length": length, "railings": railings}))
}

/// With `railings`, a railing of the default type down each side of stair or ramp `id`: their ids.
pub(super) fn sides(c: &str, s: &mut Session, p: &Value, id: Id, level: Guid) -> Result<Vec<Id>, String> {
    if !flag(c, p, "railings")? {
        return Ok(Vec::new());
    }
    let type_name = s.model.default_type("railing").map(String::from).ok_or_else(|| bad(c, "the model has no railing types"))?;
    let m = s.model_mut();
    let host = m.guid(id);
    let railing = |side| Railing {
        params: Default::default(),
        type_name: type_name.clone(),
        level,
        path: Vec::new(),
        base_offset: 0.0,
        host: Some(host),
        side: Some(side),
        hosts: Vec::new(),
        flip: false,
        parts: Vec::new(),
    };
    Ok([Side::Left, Side::Right].into_iter().map(|side| m.insert(Element::Railing(railing(side)))).collect())
}

pub(super) fn ramp(s: &mut Session, p: &Value) -> R {
    let c = "ramp";
    let m = &s.model;
    // What a new ramp starts with: the project's code's.
    let new_ramp = m.rules::<crate::codes::checks::RampRules>();
    let path: Vec<crate::model::RampSeg> = match p.get("path") {
        v if absent(v) => Vec::new(),
        Some(v @ Value::Array(a)) if a.len() <= 200 => {
            serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`path` is [{{to: [x,y], landing?, arc?, slope?}}, …]: {e}")))?
        }
        _ => return Err(bad(c, "`path` is a list of at most 200 segments [{to: [x,y], landing?, arc?, slope?}, …]")),
    };
    let mut sketch = sketch_param(c, p, "sketch", &[])?.unwrap_or_default();
    match p.get("runs") {
        v if absent(v) => {}
        Some(v @ Value::Array(a)) if a.len() <= 200 => {
            let runs: Vec<[P2; 2]> = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`runs` is [[[x,y],[x,y]], …]: {e}")))?;
            sketch
                .extend(runs.into_iter().map(|[a, b]| SketchLine { style: Some(crate::model::RAMP_RUN.into()), ..SketchLine::new(a, b) }));
        }
        _ => return Err(bad(c, "`runs` is a list of at most 200 lines [[[x,y],[x,y]], …]")),
    }
    // A sketched one's foot is the middle of its start line.
    let first_run = sketch.iter().find(|l| l.style.as_deref() == Some(crate::model::RAMP_RUN)).map(|l| l.middle());
    let start = match (first_run, point_opt(c, p, "start")?) {
        (_, Some(s)) => s,
        (Some(s), None) => micron(s),
        (None, None) => point_req(c, p, "start")?,
    };
    let angle = match path.first() {
        Some(first) if first.to.dist(start) > 1e-6 => degrees((first.to - start).1.atan2((first.to - start).0).to_degrees()),
        _ => climb(c, p, start)?,
    };
    let level = level_param(c, m, p, "level")?;
    let (mut top_level, mut height) = top_param(c, m, p, level)?;
    let type_name = match string(c, p, "type")? {
        Some(t) => t,
        None => m.default_type("ramp").map(String::from).unwrap_or_default(),
    };
    let mut r = Ramp {
        type_name,
        line: match p.get("line") {
            v if absent(v) => Default::default(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| bad(c, "`line` is \"left\", \"centre\" or \"right\": the line `path` is drawn along"))?,
            None => Default::default(),
        },
        params: Default::default(),
        level,
        top_level,
        height,
        start,
        angle,
        width: num(c, p, "width")?.unwrap_or(new_ramp.width),
        slope: num(c, p, "slope")?.unwrap_or(new_ramp.slope),
        landings: landings_param(c, p)?,
        path,
        sketch,
        flipped: flag(c, p, "flipped")?,
    };
    // Drawn along a line, it climbs as high as its flights rise: to its top level when they reach it, else that high.
    if !r.path.is_empty() {
        let rise = crate::ramps::path_rise(&r);
        let (bottom, top) = m.span(level, 0.0, top_level, height);
        if (top - bottom - rise).abs() > 1.0 {
            (top_level, height) = (None, (rise * 1000.0).round() / 1000.0);
        }
        (r.top_level, r.height) = (top_level, height);
    }
    let length: f64 = stairs::ramp(m, &r).runs.iter().map(|r| r.length).sum();
    let level = r.level;
    let id = s.model_mut().insert(Element::Ramp(r));
    let railings = sides(c, s, p, id, level)?;
    Ok(json!({"id": id, "length": hundredth(length), "railings": railings}))
}

pub(super) fn railing(s: &mut Session, p: &Value) -> R {
    let c = "railing";
    let m = &s.model;
    let type_name = type_param(c, p, m, "railing")?;
    let base = |level, path, host, side| Railing {
        params: Default::default(),
        type_name: type_name.clone(),
        level,
        path,
        base_offset: 0.0,
        host,
        side,
        hosts: Vec::new(),
        flip: false,
        parts: Vec::new(),
    };
    let made: Vec<Railing> = match id_opt(c, p, "host")? {
        // Along a stair's or a ramp's sides.
        Some(host) => {
            let level = m.elements.get(host).and_then(|e| m.level_of(e)).ok_or_else(|| bad(c, format!("no stair or ramp {host}")))?;
            let sides = match string(c, p, "side")?.as_deref() {
                None => vec![Side::Left, Side::Right],
                Some("left") => vec![Side::Left],
                Some("right") => vec![Side::Right],
                Some(other) => return Err(bad(c, format!("`side` is left or right, going up, not `{other}`"))),
            };
            sides.into_iter().map(|side| base(level, Vec::new(), Some(host), Some(side))).collect()
        }
        None => {
            let mut r = base(level_param(c, m, p, "level")?, points(c, p, "path")?, None, None);
            r.base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
            if let Some(Value::Array(a)) = p.get("hosts") {
                r.hosts = a.iter().take(MAX_POINTS + 1).map(|v| element_id(c, m, v).map(|id| m.guid(id))).collect::<Result<_, _>>()?;
            }
            vec![r]
        }
    };
    let m = s.model_mut();
    let ids: Vec<Id> = made.into_iter().map(|r| m.insert(Element::Railing(r))).collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn railing_hosts(s: &mut Session, p: &Value) -> R {
    let c = "railing_hosts";
    let m = &s.model;
    let id = ids_param(c, m, p)?.into_iter().next().ok_or_else(|| bad(c, "`id` is required"))?;
    let Some(Element::Railing(rl)) = m.elements.get(id) else { return Err(bad(c, format!("{id} isn't a railing"))) };
    let mut rl = rl.clone();
    let list = |key: &str| -> Result<Vec<Guid>, String> {
        match p.get(key) {
            v if absent(v) => Ok(Vec::new()),
            Some(Value::Array(a)) if a.len() <= MAX_POINTS => a.iter().map(|v| element_id(c, m, v).map(|id| m.guid(id))).collect(),
            Some(v) => Err(bad(c, format!("`{key}` is a list of up to {MAX_POINTS} element ids, not {v}"))),
            None => Ok(Vec::new()),
        }
    };
    let (add, remove) = (list("add")?, list("remove")?);
    if rl.host.is_some_and(|h| remove.contains(&h)) {
        // Its line stays where it is, as a path; it stops following that stair or ramp.
        rl.path = stairs::railing(m, &rl).into_iter().map(|(p, _)| p).collect();
        rl.host = None;
        rl.side = None;
    }
    rl.hosts.retain(|h| !remove.contains(h));
    for g in add {
        if let Some(e) = m.elements.get(g)
            && !matches!(e, Element::Stair(_) | Element::Ramp(_) | Element::Floor(_) | Element::Roof(_) | Element::Toposolid(_))
        {
            return Err(bad(
                c,
                format!("{} is a {}; a railing follows stairs, ramps, floors, roofs and toposolids", m.shown(g), e.category()),
            ));
        }
        if rl.host != Some(g) && !rl.hosts.contains(&g) {
            rl.hosts.push(g);
        }
    }
    let hosts: Vec<Id> = crate::railings::hosts(&rl).into_iter().filter_map(|g| m.elements.id(g)).collect();
    s.model_mut().elements.insert(id, Element::Railing(rl));
    Ok(json!({"hosts": hosts}))
}

pub(super) fn railing_part(s: &mut Session, p: &Value) -> R {
    let c = "railing_part";
    let m = &s.model;
    let id = ids_param(c, m, p)?.into_iter().next().ok_or_else(|| bad(c, "`id` is required"))?;
    let Some(Element::Railing(rl)) = m.elements.get(id) else { return Err(bad(c, format!("{id} isn't a railing"))) };
    let mut rl = rl.clone();
    let made = crate::railings::made(m, &rl);
    let at = |v: &Value| -> Result<crate::model::PartAt, String> {
        serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("a part is {{kind: rail|post|baluster|panel, name?, index}}: {e}")))
    };
    let mut targets: Vec<crate::model::PartAt> = Vec::new();
    if let Some(v) = p.get("part").filter(|v| !v.is_null()) {
        targets.push(at(v)?);
    }
    match p.get("parts") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= crate::railings::MAX_EDITS => {
            for v in a {
                targets.push(at(v)?);
            }
        }
        Some(v) => return Err(bad(c, format!("`parts` is a list of up to {} parts, not {v}", crate::railings::MAX_EDITS))),
        None => {}
    }
    for t in &targets {
        if !made.iter().any(|x| x.at == *t) && !rl.parts.iter().any(|x| x.at == *t) {
            return Err(bad(c, format!("railing {id} has no {}", crate::railings::named(t))));
        }
    }
    let reset = flag(c, p, "reset")?;
    let exclude = optional_flag(c, p, "exclude")?;
    let height = match p.get("height") {
        Some(Value::Null) => Some(None),
        _ => num(c, p, "height")?.map(Some),
    };
    let material = match p.get("material") {
        Some(Value::Null) => Some(None),
        Some(Value::String(x)) if x.is_empty() => Some(None),
        _ => string(c, p, "material")?.map(Some),
    };
    let params: Option<serde_json::Map<String, Value>> = match p.get("params") {
        v if absent(v) => None,
        Some(Value::Object(o)) => Some(o.clone()),
        Some(v) => return Err(bad(c, format!("`params` is {{name: value, …}} (null takes one off), not {v}"))),
        None => None,
    };
    let (start, end) = (num(c, p, "extend_start")?, num(c, p, "extend_end")?);
    for t in targets {
        let k = match rl.parts.iter().position(|x| x.at == t) {
            Some(k) => k,
            None => {
                rl.parts.push(crate::model::RailingPartEdit { at: t.clone(), ..Default::default() });
                rl.parts.len() - 1
            }
        };
        let Some(e) = rl.parts.get_mut(k) else { continue };
        if reset {
            *e = crate::model::RailingPartEdit { id: e.id, guid: e.guid, at: t, ..Default::default() };
        }
        if let Some(x) = exclude {
            e.excluded = x;
        }
        if let Some(h) = height {
            e.height = h;
        }
        if let Some(mat) = &material {
            e.material.clone_from(mat);
        }
        if let Some(x) = start {
            e.extend_start = x;
        }
        if let Some(x) = end {
            e.extend_end = x;
        }
        for (k, v) in params.iter().flatten() {
            if v.is_null() {
                e.params.remove(k);
            } else {
                e.params.insert(k.clone(), v.clone());
            }
        }
    }
    rl.parts.retain(|e| !e.is_empty());
    let listed = railing_parts_listed(&made, &rl);
    s.model_mut().elements.insert(id, Element::Railing(rl));
    Ok(json!({"parts": listed}))
}

/// Every part a railing's type makes (`made`), as `railing_part` lists it: which it is, its category and IFC class, its
/// material, and what the railing changes of it.
pub(super) fn railing_parts_listed(made: &[crate::railings::Part], rl: &crate::model::Railing) -> Vec<Value> {
    let mut seen = std::collections::BTreeSet::new();
    made.iter()
        .filter(|x| seen.insert(x.at.clone()))
        .map(|x| {
            let e = rl.parts.iter().find(|e| e.at == x.at);
            let (class, kind, user) = crate::railings::ifc_class(x.at.kind);
            let mut v = json!({
                "kind": x.at.kind, "name": x.at.name, "index": x.at.index, "category": x.at.kind.category(),
                "ifc": format!("{class}.{}", user.unwrap_or(kind)),
                "material": e.and_then(|e| e.material.clone()).unwrap_or_else(|| x.material.clone()),
                "excluded": e.is_some_and(|e| e.excluded),
            });
            if let Some(e) = e {
                if let Some(h) = e.height {
                    v["height"] = json!(h);
                }
                if e.extend_start != 0.0 {
                    v["extend_start"] = json!(e.extend_start);
                }
                if e.extend_end != 0.0 {
                    v["extend_end"] = json!(e.extend_end);
                }
                if !e.params.is_empty() {
                    v["params"] = json!(e.params);
                }
            }
            v
        })
        .collect()
}

pub(super) fn roof(s: &mut Session, p: &Value) -> R {
    let c = "roof";
    let m = &s.model;
    let levels = m.levels();
    let level = if absent(p.get("level")) {
        levels.get(1).or(levels.first()).map(|(id, _)| m.guid(*id)).ok_or_else(|| bad(c, "the model has no levels"))?
    } else {
        level_param(c, m, p, "level")?
    };
    let type_name = type_param(c, p, m, "roof")?;
    let extrusion: Option<Extrusion> = shaped(c, p, "extrusion", "{line: [[x,y],[x,y]], profile: [[along, up],…], from?, to}")?;
    let drawn = sketched(c, p, "courtyards", &[])?;
    let lines = drawn.as_ref().map(|(_, lines)| lines.clone()).unwrap_or_default();
    let sketch = unslope(&lines);
    let given = !absent(p.get("boundary")) || drawn.is_some();
    let overhang = num(c, p, "overhang")?.unwrap_or(if given || extrusion.is_some() { 0.0 } else { 500.0 });
    let (boundary, found) = match (drawn, given, &extrusion) {
        (Some((r, _)), ..) => (r.outer, r.holes),
        (None, true, _) => (ring(points(c, p, "boundary")?), Vec::new()),
        (None, false, Some(_)) => (Vec::new(), Vec::new()),
        (None, false, None) => roof_footprint(m, level, overhang).map_err(|e| bad(c, e))?,
    };
    let mut r = Roof {
        imported: None,
        params: Default::default(),
        type_name,
        level,
        boundary,
        courtyards: rings(c, p, "courtyards")?.unwrap_or(found),
        slope: if extrusion.is_some() { 0.0 } else { num(c, p, "slope")?.unwrap_or(30.0) },
        overhang,
        gable: flag(c, p, "gable")?,
        gables: shaped(c, p, "gables", "a list of edge numbers")?.unwrap_or_default(),
        slopes: shaped(c, p, "slopes", "a list of degrees, one for each edge")?.unwrap_or_default(),
        offset: num(c, p, "offset")?.unwrap_or(0.0),
        openings: rings(c, p, "openings")?.unwrap_or_default(),
        join: id_opt(c, p, "join")?,
        extrusion,
        sketch,
        shape: Default::default(),
        framing: None,
    };
    // Its sketch lines' slopes are its edges', unless it is given `slopes`.
    if absent(p.get("slopes")) {
        r.slopes = slopes_of_edges(&r, &lines, &[]);
    }
    define_roof_slopes(m, &mut r, &lines).map_err(|e| bad(c, e))?;
    // Match sketch slopes before moving the edges: offsets keep their numbers, not their locations.
    // An edited boundary is already the eave outline, so this applies only at creation.
    if given && r.extrusion.is_none() {
        r.boundary = roof_eaves(&r.boundary, overhang)
            .ok_or_else(|| bad(c, format!("`boundary` is too small for an overhang of {overhang} mm; make it less")))?;
        r.courtyards = r
            .courtyards
            .iter()
            .map(|ring| {
                roof_eaves(ring, -overhang)
                    .ok_or_else(|| bad(c, format!("a courtyard is too small for an overhang of {overhang} mm; make it less")))
            })
            .collect::<Result<_, _>>()?;
        if overhang != 0.0 {
            // The input curves describe the wall line, not the eaves. Picking and Edit Boundary must use the actual outline.
            r.sketch.clear();
        }
    }
    let id = s.model_mut().insert(Element::Roof(r));
    Ok(json!({"id": id}))
}

/// `lines` as a roof keeps them: none holds a `slope`, which the roof keeps as its `slopes`.
pub(super) fn unslope(lines: &[SketchLine]) -> Vec<SketchLine> {
    lines.iter().map(|l| SketchLine { slope: None, defines_slope: None, ..l.clone() }).collect()
}

/// Per-line slope definition overrides the existing gable choice, without discarding its pitch.
/// Resolve automatic gables before applying explicit choices so they cannot override the sketch.
pub(super) fn define_roof_slopes(m: &Model, r: &mut Roof, lines: &[SketchLine]) -> Result<(), String> {
    let said: Vec<_> = lines.iter().filter_map(|l| Some((l.points(), l.defines_slope?))).collect();
    if said.is_empty() {
        return Ok(());
    }
    let up = m.roof_uprights(r)?;
    let gables: Vec<usize> = r
        .edges()
        .enumerate()
        .filter_map(|(i, (a, b))| {
            let upright = said.iter().find(|(drawn, _)| sketch::along(drawn, a, b)).map_or(up[i], |(_, defines)| !defines);
            upright.then_some(i)
        })
        .collect();
    if gables.iter().copied().eq(up.iter().enumerate().filter(|(_, u)| **u).map(|(i, _)| i)) {
        return Ok(());
    }
    r.gables = gables;
    r.gable = false;
    Ok(())
}

/// The `slopes` of roof `r`'s footprint edges, as the sketch `lines` that say a `slope` give them: an edge along such a line has
/// its slope, 0 meaning the roof's; any other edge the one it had along an edge of `was` (an edited roof's edges, each with its
/// slope), else 0. Empty when none has a slope, and for a footprint too big to pitch, whose slopes nothing reads.
pub(super) fn slopes_of_edges(r: &Roof, lines: &[SketchLine], was: &[((P2, P2), f64)]) -> Vec<f64> {
    let said: Vec<(Vec<P2>, f64)> = lines.iter().filter_map(|l| Some((l.points(), l.slope?))).collect();
    if r.edges().count() > crate::model::MAX_ROOF_POINTS || (said.is_empty() && was.iter().all(|(_, s)| *s == 0.0)) {
        return Vec::new();
    }
    let within = |(a, b): (P2, P2), (c, d): (P2, P2)| geom::dist_to_segment(c, a, b) <= TOL && geom::dist_to_segment(d, a, b) <= TOL;
    let slopes: Vec<f64> = r
        .edges()
        .map(|e| {
            let own = said.iter().find(|(drawn, _)| sketch::along(drawn, e.0, e.1)).map(|(_, s)| *s);
            own.or_else(|| was.iter().find(|(old, _)| within(*old, e)).map(|(_, s)| *s)).unwrap_or(0.0)
        })
        .collect();
    if slopes.iter().all(|s| *s == 0.0) { Vec::new() } else { slopes }
}

/// A dormer on a roof's slope: its front wall across the slope through `at`, its cheek walls back
/// up the slope until the roof rises to their tops, all standing on the roof; a gable roof over
/// them, running back into the host's and ending where it meets it; the host open inside its walls.
pub(super) fn dormer(s: &mut Session, p: &Value) -> R {
    let c = "dormer";
    let m = &s.model;
    let host = id_opt(c, p, "host")?.ok_or_else(|| bad(c, "`host`, the roof it stands on, is required"))?;
    let hr = match m.elements.get(host) {
        Some(Element::Roof(r)) if r.join.is_none() => r.clone(),
        _ => return Err(bad(c, format!("{host} isn't a roof that joins none"))),
    };
    let at = point_req(c, p, "at")?;
    let (w, height, slope) =
        (num(c, p, "width")?.unwrap_or(1600.0), num(c, p, "height")?.unwrap_or(1200.0), num(c, p, "slope")?.unwrap_or(30.0));
    let type_name = type_param(c, p, m, "wall")?;
    let t = m.types.wall.get(&type_name).map_or(0.0, |wt| wt.thickness);
    if !(w > t + TOL && height > TOL && slope > 0.0 && slope <= MAX_SLOPE) {
        return Err(bad(
            c,
            format!("it needs `width` wider than its walls ({t} mm), some `height`, and `slope` from 0 to {MAX_SLOPE} degrees"),
        ));
    }
    let faces = m.roof_faces(&hr).map_err(|e| bad(c, e))?;
    // Over a slope: inside its outline, and not in a hole in it.
    let over = |loops: &[Vec<P2>], q: P2| loops.iter().filter(|l| geom::contains(l, q)).count() % 2 == 1;
    let (loops, under) = faces
        .into_iter()
        .find(|(loops, _)| over(loops, at))
        .ok_or_else(|| bad(c, format!("[{}, {}] isn't over roof {host}", at.0, at.1)))?;
    let tan_h = under.g.length();
    if tan_h < 1e-6 {
        return Err(bad(c, format!("roof {host} is level at [{}, {}]: a dormer stands on a slope", at.0, at.1)));
    }
    // Up the slope, and across it to the left; the host's top at the front, where the walls stand.
    let (u, n) = (under.g.unit(), under.g.unit().perp());
    let front = under.at(at) + m.roof_rise(&hr, &under);
    let (tan, rise) = (slope.to_radians().tan(), m.types.roof.get(&hr.type_name).map_or(0.0, |rt| rt.thickness) / slope.to_radians().cos());
    let (eave, ridge) = (front + height, front + height + w / 2.0 * tan);
    // How far up the slope the host rises to its walls' tops, and to its roof's ridge, top and underside.
    let (cheek, back) = (height / tan_h, (ridge + rise - front) / tan_h);
    if !over(&loops, at + u * back) {
        return Err(bad(c, format!("it runs back over roof {host}'s ridge; set it lower down the slope, or make it lower or narrower")));
    }
    let level = hr.level;
    let base_offset = front - m.elevation(level);
    let (h, f) = (w / 2.0 + t / 2.0, t / 2.0);
    let boundary = [at - u * f + n * h, at - u * f - n * h, at + u * back - n * h, at + u * back + n * h].map(micron).to_vec();
    let model = s.model_mut();
    let roof = model.insert(Element::Roof(Roof {
        imported: None,
        params: Default::default(),
        type_name: hr.type_name.clone(),
        level,
        boundary,
        courtyards: Vec::new(),
        slope,
        overhang: f,
        gable: false,
        gables: vec![0, 2],
        slopes: Vec::new(),
        offset: eave - model.elevation(level),
        openings: Vec::new(),
        join: Some(host),
        extrusion: None,
        sketch: Vec::new(),
        shape: Default::default(),
        framing: None,
    }));
    let roof_guid = model.guid(roof);
    let wall = |start: P2, end: P2| {
        Element::Wall(Wall {
            params: Default::default(),
            type_name: type_name.clone(),
            level,
            start,
            end,
            top_level: None,
            height: ridge - front,
            base_offset,
            top_offset: 0.0,
            arc: 0.0,
            location: Location::Centre,
            attach_top: Some(roof_guid),
            attach_base: Some(host),
            room_bounding: true,
            join: true,
            curtain: None,
            panel_of: None,
            slant: 0.0,
            profile: Vec::new(),
            framing_edits: Vec::new(),
            imported: None,
        })
    };
    let (l, r) = (micron(at + n * (w / 2.0)), micron(at - n * (w / 2.0)));
    let walls = [wall(r, l), wall(l, micron(l + u * cheek)), wall(micron(r + u * cheek), r)].map(|e| model.insert(e));
    // The host open inside its walls, up to where its top meets the dormer's underside.
    let (a, inner) = (w / 2.0 - f, |x: f64| (height + (w / 2.0 - x.abs()) * tan) / tan_h);
    let hole = [(a, f), (a, inner(a)), (0.0, inner(0.0)), (-a, inner(a)), (-a, f)].map(|(x, y)| micron(at + n * x + u * y)).to_vec();
    if let Some(Element::Roof(r)) = model.elements.get_mut(host) {
        r.openings.push(hole);
    }
    let window = match string(c, p, "window")? {
        Some(ty) => Some(opening(s, &json!({"wall": walls[0], "type": ty, "sill": 100}), false)?["id"].clone()),
        None => None,
    };
    Ok(json!({"roof": roof, "walls": walls, "window": window}))
}

/// A sketch line as a command takes it: `[[x,y],[x,y]]` straight, `[[x,y],[x,y],[x,y]]` an arc from the first to the
/// second through the third, or `{start, end, through?, id?}`, `id` one of the sketch's lines it keeps.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(super) enum Given {
    Line([P2; 2]),
    Arc([P2; 3]),
    Full(Box<sketch::RawSketchLine>),
}

pub(super) const SKETCH_SHAPE: &str = "a list of lines, each [[x,y],[x,y]], an arc [[x,y],[x,y],[x,y]] (its ends, then a point it passes \
     through) or an object: `id?` and a curve's fields, `start` and `end` (with `arc` degrees or a `through` point), \
     `points` (with `arcs` and `closed`), `centre` and `radius`, `centre` and `radii` (with `angle` and `span`), `control` \
     (with `knots`), or `fit` (with `start_tangent` and `end_tangent`)";

/// The lines given under `key`, a line given an `id` keeping that of the line of `old` (the sketch being edited) it names.
pub(super) fn sketch_param(c: &str, p: &Value, key: &str, old: &[SketchLine]) -> Result<Option<Vec<SketchLine>>, String> {
    let Some(given) = shaped::<Vec<Given>>(c, p, key, SKETCH_SHAPE)? else { return Ok(None) };
    given
        .into_iter()
        .enumerate()
        .map(|(i, g)| match g {
            Given::Line([a, b]) => Ok(SketchLine::new(a, b)),
            Given::Arc([a, b, t]) => Ok(SketchLine::arc(a, b, t)),
            Given::Full(k) => {
                let curve = k.fields().curve().map_err(|e| bad(c, format!("`{key}` line {i}: {e}")))?;
                let mut l = SketchLine {
                    style: k.style.clone(),
                    invisible: k.invisible,
                    slope: k.slope,
                    defines_slope: k.defines_slope,
                    ..SketchLine::from(curve)
                };
                if k.id != 0 {
                    let id = k.id;
                    let was = old.iter().find(|o| o.id == id).ok_or_else(|| {
                        bad(c, format!("`{key}` line {i}: {id} isn't a line of this sketch; leave `id` out for a new one"))
                    })?;
                    (l.id, l.guid) = (was.id, was.guid);
                    // Sent back by its id, it keeps the style and the invisibility it had, unless it is given them again.
                    l.style = l.style.or_else(|| was.style.clone());
                    if p.get(key).and_then(|v| v.get(i)).is_none_or(|o| o.get("invisible").is_none()) {
                        l.invisible = was.invisible;
                    }
                }
                Ok(l)
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// `sketch`: lines drawn in any order, solved into one outline (counter-clockwise) and its holes (clockwise), as
/// `sketch.rs` solves them, and the lines, to keep; None when it isn't given. Given with `boundary` or `holes` (the key the
/// element's holes go by), it's refused. A line given an `id` keeps that of the line of `old` it names.
pub(super) fn sketched(c: &str, p: &Value, holes: &str, old: &[SketchLine]) -> Result<Option<(geom::Region, Vec<SketchLine>)>, String> {
    let Some(lines) = sketch_param(c, p, "sketch", old)? else { return Ok(None) };
    if ["boundary", holes].iter().any(|k| !k.is_empty() && !absent(p.get(*k))) {
        return Err(bad(c, format!("give the outline as `sketch` or `boundary` (with `{holes}`), not both")));
    }
    match sketch::solve_one(&lines) {
        Ok(r) => Ok(Some((r, lines))),
        Err(e) => Err(bad(c, format!("the sketch isn't one outline: {}", sketch::say(&e, &sketch::namer(&lines))))),
    }
}

/// A ring given as points (a boundary, an opening), any point repeating the one before it (or at its end, the first) left
/// out, and the points a millimetre from the one before, so a click twice on a corner is one. Whether it is simple, no edge
/// across another or along it, [`Model::check_edits`] says after the command (`modify` is held to it too); fewer than
/// three points, or no area, [`Model::check`] refuses.
pub(super) fn ring(given: Vec<P2>) -> Vec<P2> {
    let mut r: Vec<P2> = Vec::with_capacity(given.len());
    for q in given {
        if r.last().is_none_or(|l| l.dist(q) > TOL) {
            r.push(q);
        }
    }
    while r.len() > 1 && r.first().zip(r.last()).is_some_and(|(a, b)| a.dist(*b) <= TOL) {
        r.pop();
    }
    r
}

/// Rings given under `key` (a floor's openings, a roof's courtyards), each cleaned as [`ring`] cleans one.
pub(super) fn rings(c: &str, p: &Value, key: &str) -> Result<Option<Vec<Vec<P2>>>, String> {
    let Some(given) = shaped::<Vec<Vec<P2>>>(c, p, key, "a list of outlines [[[x,y],…],…]")? else { return Ok(None) };
    Ok(Some(given.into_iter().map(ring).collect()))
}

pub(super) fn sketch_lines(s: &mut Session, p: &Value) -> R {
    let c = "sketch";
    if let Some(wall) = p.get("wall").filter(|v| !v.is_null()) {
        let m = &s.model;
        let id = element_id(c, m, wall)?;
        let w = m.wall(id).ok_or_else(|| bad(c, format!("element {id} is not a wall")))?;
        let name = string(c, p, "face")?.ok_or_else(|| bad(c, "`face` is required with `wall`"))?;
        let mut face = WallFace::parse(&name).ok_or_else(|| {
            let names: Vec<&str> = WallFace::ALL.iter().map(|f| f.named()).collect();
            bad(c, format!("`face` is one of {}, not `{name}`", names.join(", ")))
        })?;
        let offset = num(c, p, "offset")?.unwrap_or(0.0);
        if !offset.is_finite() {
            return Err(bad(c, "`offset` must be a finite length"));
        }
        if face.is_core() && walls::core_faces(m, w).is_none() {
            face = face.with_core(false);
        }
        let line = walls::face_line(m, id, face, offset).ok_or_else(|| bad(c, format!("wall {id} has no line on {}", face.named())))?;
        let line = serde_json::to_value(crate::curves::Fields::of(&line)).unwrap_or_default();
        return Ok(json!({"wall": id, "face": face.named(), "offset": offset, "line": line}));
    }
    let lines = sketch_param(c, p, "lines", &[])?.ok_or_else(|| bad(c, "`lines` [[[x,y],[x,y]],…] is required"))?;
    let profile = sketch::solve(&lines)
        .map_err(|e| bad(c, format!("the lines don't make closed loops: {}", sketch::say(&e, &sketch::namer(&lines)))))?;
    let regions: Vec<Value> =
        profile.regions.iter().map(|r| json!({"outline": r.outer, "holes": r.holes, "area_m2": m2(r.area())})).collect();
    Ok(json!({"regions": regions, "area_m2": m2(profile.area())}))
}

/// An element's sketch: the one it keeps, while that still draws its outline and holes; else their edges, as new lines.
pub(super) fn boundary_now(m: &Model, e: &Element) -> Option<Vec<SketchLine>> {
    let (outline, holes) = match e {
        Element::Floor(f) => (f.boundary.clone(), f.openings.clone()),
        Element::Ceiling(x) => (x.boundary.clone(), x.openings.clone()),
        Element::Roof(r) if r.extrusion.is_none() => (r.boundary.clone(), r.courtyards.clone()),
        Element::Shaft(sh) => (sh.boundary.clone(), sh.openings.clone()),
        _ => return None,
    };
    let kept = e.sketch().filter(|ls| sketch::draws(ls, &outline, &holes)).cloned();
    let mut lines = kept.unwrap_or_else(|| sketch::lines_of(&outline, &holes));
    // A roof's lines say the slope their edges share, when they have one of their own.
    if let Element::Roof(r) = e
        && r.edges().count() <= crate::model::MAX_ROOF_POINTS
    {
        let up = m.roof_uprights(r).ok()?;
        for l in &mut lines {
            let drawn = l.points();
            let defines: Vec<bool> =
                r.edges().enumerate().filter(|(_, (a, b))| sketch::along(&drawn, *a, *b)).map(|(i, _)| !up[i]).collect();
            l.defines_slope = defines.first().copied().filter(|first| defines.iter().all(|d| d == first));
            let mine: Vec<f64> = r
                .edges()
                .enumerate()
                .filter(|(_, (a, b))| sketch::along(&drawn, *a, *b))
                .map(|(i, _)| r.slopes.get(i).copied().unwrap_or(0.0))
                .collect();
            if !r.slopes.is_empty() {
                l.slope = mine.first().copied().filter(|first| mine.iter().all(|s| s == first));
            }
        }
    }
    Some(lines)
}

/// Revit's Edit Boundary: an element's outline and its holes redrawn as one sketch.
pub(super) fn edit_boundary(s: &mut Session, p: &Value) -> R {
    let c = "edit_boundary";
    if !absent(p.get("outline")) || !absent(p.get("outline_offset")) {
        return Err(bad(c, "`outline` and `outline_offset` are for `floor`, not `edit_boundary`: give the lines in `sketch`"));
    }
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the floor, ceiling, roof or shaft to edit, is required"))?;
    let e = m.elements.get(id).cloned().ok_or_else(|| bad(c, format!("no element {id}")))?;
    if let Some(lid) = m.elements.id(id) {
        refuse_pinned(c, m, &[lid], "change")?;
    }
    if let Element::Roof(Roof { extrusion: Some(_), .. }) = e {
        return Err(bad(c, format!("{id} is an extrusion roof: change its profile, `modify` its `extrusion`")));
    }
    // A filled region is its sketch, any number of outlines.
    if let Element::FilledRegion(r) = e {
        let Some(lines) = sketch_param(c, p, "sketch", &r.sketch)? else { return Ok(json!({"id": id, "sketch": r.sketch})) };
        let profile = sketch::solve(&lines)
            .map_err(|e| bad(c, format!("the sketch doesn't close into loops: {}", sketch::say(&e, &sketch::namer(&lines)))))?;
        let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
        s.model_mut().elements.insert(id, Element::FilledRegion(FilledRegion { sketch: lines, ..r }));
        return Ok(json!({"id": id, "area_m2": m2(profile.area())}));
    }
    // A framing system's contour, drawn with the same sketch as a floor's; its simple polygon is its own outline, with holes.
    if let Element::FramingSystem(sys) = &e {
        // The same contour a plan draws: the box its grips last gave it wins over the outline those grips replaced, so
        // Edit Boundary opens where the person moved it, not where it was before.
        let now = sys
            .envelope
            .map(|[lo, hi]| {
                let ring = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])];
                sketch::lines_of(&ring, &[])
            })
            .or_else(|| sys.outline.as_ref().map(|o| sketch::lines_of(o, &sys.holes)))
            .or_else(|| {
                m.framing_system_box(sys).map(|(lo, hi)| {
                    let ring = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])];
                    sketch::lines_of(&ring, &[])
                })
            })
            .unwrap_or_default();
        let Some((r, _lines)) = sketched(c, p, "", &now)? else { return Ok(json!({"id": id, "sketch": now})) };
        let mut new = sys.clone();
        new.outline = Some(r.outer.clone());
        new.holes = r.holes.clone();
        new.envelope = None;
        let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
        s.model_mut().elements.insert(id, Element::FramingSystem(new));
        // Its own members follow the contour just drawn, as they do when its grips move it.
        let generated = regenerate_auto(s, id, false);
        let mut out = json!({"id": id, "area_m2": m2(r.area())});
        if let Some(generated) = generated {
            out["generated"] = generated;
        }
        return Ok(out);
    }
    let now = boundary_now(m, &e)
        .ok_or_else(|| bad(c, format!("{id} isn't a floor, a ceiling, a roof's footprint, a shaft or a filled region")))?;
    if !absent(p.get("sketch"))
        && let Some((room, part)) = m.finish_of(id)
    {
        let at = m.elements.id(id).unwrap_or_default();
        return Err(bad(c, connected(m, at, part, room, "its outline is the room's boundary at the walls' faces")));
    }
    let Some((r, lines)) = sketched(c, p, "", &now)? else {
        return Ok(json!({"id": id, "sketch": now}));
    };
    let area = m2(r.area());
    let mut said = serde_json::Map::new();
    let e = match e {
        Element::Floor(f) => {
            let shape;
            (shape, said) = shape_within(m, &f, &r.outer, &r.holes);
            Element::Floor(Floor { boundary: r.outer, openings: r.holes, sketch: lines, shape, ..f })
        }
        Element::Ceiling(x) => Element::Ceiling(Ceiling { boundary: r.outer, openings: r.holes, sketch: lines, ..x }),
        Element::Shaft(sh) => Element::Shaft(Shaft { boundary: r.outer, openings: r.holes, sketch: lines, ..sh }),
        Element::Roof(old) => {
            let mut new = Roof { boundary: r.outer, courtyards: r.holes, gables: Vec::new(), sketch: unslope(&lines), ..old.clone() };
            // A slope stays with its edge too, where the edge stays or is cut in two; the lines may say it instead.
            let was: Vec<((P2, P2), f64)> = old.edges().enumerate().map(|(i, e)| (e, old.slopes.get(i).copied().unwrap_or(0.0))).collect();
            new.slopes = slopes_of_edges(&new, &lines, &was);
            // A flat one's shape keeps what stays on its top, as a floor's does.
            let holes: Vec<Vec<P2>> = new.courtyards.iter().chain(&new.openings).cloned().collect();
            (new.shape, said) = shape_within(m, &m.roof_as_floor(&old), &new.boundary, &holes);
            // A gable stays where its edge does, either way round.
            let same =
                |(a, b): (P2, P2), (c, d): (P2, P2)| (a.dist(c) <= TOL && b.dist(d) <= TOL) || (a.dist(d) <= TOL && b.dist(c) <= TOL);
            let kept: Vec<(P2, P2)> = old.edges().enumerate().filter(|(i, _)| old.gables.contains(i)).map(|(_, e)| e).collect();
            new.gables = new.edges().enumerate().filter(|(_, e)| kept.iter().any(|k| same(*k, *e))).map(|(i, _)| i).collect();
            define_roof_slopes(m, &mut new, &lines).map_err(|e| bad(c, e))?;
            Element::Roof(new)
        }
        _ => return Err(bad(c, format!("{id} isn't a floor, a ceiling, a roof's footprint or a shaft"))),
    };
    let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
    s.model_mut().elements.insert(id, e);
    let mut reply = json!({"id": id, "area_m2": area});
    if let Some(o) = reply.as_object_mut() {
        o.extend(said);
    }
    Ok(reply)
}

/// What of a floor's (or a flat roof's, seen as one) shape a new outline and openings keep, so its top round them stays
/// as it was: the points inside the outline (or on it) and in no opening; each split line cut where it leaves the outline
/// or enters an opening, the pieces inside kept; and at each end of a piece, and each new corner of the outline or an
/// opening, a point at the height the top had there, unless one is there or it was 0. And what changed, as `dropped`
/// (`{points: [[x, y], …], lines: [[[x, y], [x, y]], …]}`, what went), `cut` (the lines cut) and `added` (the points made).
pub(crate) fn shape_within(
    m: &Model,
    old: &Floor,
    outline: &[P2],
    holes: &[Vec<P2>],
) -> (crate::model::Shape, serde_json::Map<String, Value>) {
    let sh = &old.shape;
    let mut said = serde_json::Map::new();
    if sh.is_empty() {
        return (sh.clone(), said);
    }
    let was = |q: P2| (m.shape_height(old, q) * 1000.0).round() / 1000.0;
    let near = |r: &[P2], q: P2| geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
    let inside = |q: P2| (geom::contains(outline, q) || near(outline, q)) && !holes.iter().any(|h| geom::contains(h, q) && !near(h, q));
    let (mut points, gone_points): (Vec<_>, Vec<_>) = sh.points.iter().cloned().partition(|x| inside(x.at));
    let corners: Vec<P2> = outline.iter().chain(holes.iter().flatten()).copied().collect();
    let old_corners: Vec<P2> = old.boundary.iter().chain(old.openings.iter().flatten()).copied().collect();
    let edges: Vec<(P2, P2)> = std::iter::once(outline).chain(holes.iter().map(Vec::as_slice)).flat_map(geom::ring_edges).collect();
    let mut added: Vec<P2> = Vec::new();
    // A point at `q` at the height the top had there, unless one is there, it's a corner the top already meets, or it was 0.
    let mut keep_height = |points: &mut Vec<crate::model::ShapePoint>, q: P2, corner_ok: bool| {
        let known = points.iter().any(|x| x.at.dist(q) <= TOL) || (corner_ok && corners.iter().any(|c| c.dist(q) <= TOL));
        let z = was(q);
        if !known && z.abs() > 0.01 {
            points.push(crate::model::ShapePoint { at: q, z, ..Default::default() });
            added.push(q);
        }
    };
    // Each new corner where the top wasn't at 0.
    for &c in &corners {
        if !old_corners.iter().any(|o| o.dist(c) <= TOL) {
            keep_height(&mut points, c, false);
        }
    }
    let (mut lines, mut gone_lines, mut cut) = (Vec::new(), Vec::new(), Vec::new());
    for l in &sh.lines {
        // Where it crosses an edge, or passes a corner: the pieces between, those inside kept.
        let mut ts = vec![0.0, 1.0];
        ts.extend(edges.iter().filter_map(|&(a, b)| geom::crossing(l.a, l.b, a, b)));
        ts.extend(corners.iter().filter(|c| geom::dist_to_segment(**c, l.a, l.b) <= TOL).map(|c| geom::param_on_segment(*c, l.a, l.b)));
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let at = |t: f64| l.a + (l.b - l.a) * t;
        let mut pieces: Vec<(f64, f64)> = Vec::new();
        for w in ts.windows(2) {
            if let [t0, t1] = *w
                && inside(at((t0 + t1) / 2.0))
            {
                match pieces.last_mut() {
                    Some(last) if (last.1 - t0).abs() < 1e-9 => last.1 = t1,
                    _ => pieces.push((t0, t1)),
                }
            }
        }
        let pieces: Vec<(P2, P2)> = pieces.into_iter().map(|(t0, t1)| (at(t0), at(t1))).filter(|(a, b)| a.dist(*b) > TOL).collect();
        match pieces.as_slice() {
            [] => gone_lines.push(l.clone()),
            [(a, b)] if a.dist(l.a) <= TOL && b.dist(l.b) <= TOL => lines.push(l.clone()),
            _ => {
                cut.push([l.a, l.b]);
                lines.extend(pieces.iter().map(|&(a, b)| crate::model::SplitLine { a, b, ..Default::default() }));
            }
        }
    }
    // Each end of a line kept a point or a corner, at the height the top had there.
    for end in lines.iter().flat_map(|l| [l.a, l.b]).collect::<Vec<_>>() {
        keep_height(&mut points, end, true);
    }
    if !gone_points.is_empty() || !gone_lines.is_empty() {
        said.insert(
            "dropped".into(),
            json!({
                "points": gone_points.iter().map(|x| x.at).collect::<Vec<_>>(),
                "lines": gone_lines.iter().map(|l| [l.a, l.b]).collect::<Vec<_>>(),
            }),
        );
    }
    if !cut.is_empty() {
        said.insert("cut".into(), json!(cut));
    }
    if !added.is_empty() {
        said.insert("added".into(), json!(added));
    }
    (crate::model::Shape { points, lines }, said)
}

/// A shape's point as a command takes it; `id` keeps the point it names, and a `guid` sent back with it is let be.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PointIn {
    #[serde(default)]
    id: Option<Id>,
    #[serde(default, rename = "guid")]
    _guid: Option<Guid>,
    at: P2,
    #[serde(default)]
    z: Option<f64>,
}

/// A split line as a command takes it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LineIn {
    #[serde(default)]
    id: Option<Id>,
    #[serde(default, rename = "guid")]
    _guid: Option<Guid>,
    a: P2,
    b: P2,
}

/// The floor or flat roof `id` names, by its id, with params that are only `keys`: as shape editing sees it
/// (`Model::shapeable`), a roof's top as a floor's.
pub(super) fn shaped_floor(c: &str, s: &Session, p: &Value, keys: &[&str]) -> Result<(Id, Floor), String> {
    if let Some(key) = p.as_object().and_then(|o| o.keys().find(|k| !keys.contains(&k.as_str()))) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let m = &s.model;
    let key = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the floor, flat roof or toposolid to shape, is required"))?;
    let id = m.elements.id(key).ok_or_else(|| bad(c, format!("no element {key}")))?;
    m.shapeable(id).map(|f| (id, f)).map_err(|e| bad(c, format!("{id}: {e}")))
}

/// Element `id`'s shape given anew: a floor's or a roof's.
pub(super) fn put_shape(s: &mut Session, id: Id, shape: crate::model::Shape) {
    if let Some(sh) = s.model_mut().elements.get_mut(id).and_then(Element::shape_mut) {
        *sh = shape;
    }
}

/// A height as a command takes it, mm: `z`, finite and in range.
pub(super) fn height(c: &str, z: f64) -> Result<f64, String> {
    (z.is_finite() && z.abs() <= MAX_COORD).then_some(z).ok_or_else(|| bad(c, format!("`z` must be a number in mm, got {z}")))
}

/// Each end of `lines` that is none of `points` and no corner of `f`'s outline or openings, made a point at the height
/// `f`'s top has there with `points` and no lines.
pub(super) fn loose_ends(m: &Model, f: &Floor, points: &mut Vec<crate::model::ShapePoint>, lines: &[crate::model::SplitLine]) {
    let corners: Vec<P2> = f.boundary.iter().chain(f.openings.iter().flatten()).copied().collect();
    let base = Floor { shape: crate::model::Shape { points: points.clone(), lines: Vec::new() }, ..f.clone() };
    for end in lines.iter().flat_map(|l| [l.a, l.b]) {
        let known = |q: &P2| q.dist(end) <= TOL;
        if !points.iter().any(|x| known(&x.at)) && !corners.iter().any(known) {
            points.push(crate::model::ShapePoint { at: end, z: m.shape_height(&base, end), ..Default::default() });
        }
    }
}

/// What `edit_shape` says of a floor's shape: its points and split lines, its corners at their heights, how many planes
/// its top is, and its lowest and highest.
pub(super) fn shape_reply(m: &Model, id: Id, f: &Floor) -> Value {
    let points: Vec<Value> = f.shape.points.iter().map(|x| json!({"id": x.id, "at": x.at, "z": x.z})).collect();
    let lines: Vec<Value> = f.shape.lines.iter().map(|l| json!({"id": l.id, "a": l.a, "b": l.b})).collect();
    let corners: Vec<Value> =
        f.boundary.iter().chain(f.openings.iter().flatten()).map(|q| json!({"at": q, "z": hundredth(m.shape_height(f, *q))})).collect();
    json!({"id": id, "points": points, "lines": lines, "corners": corners, "faces": shape_faces(m, f), "top": top_range(m, f)})
}

/// How many planes a floor's top is.
pub(super) fn shape_faces(m: &Model, f: &Floor) -> usize {
    if f.shape.is_empty() { 1 } else { m.shape_planes(f).map_or(1, |planes| planes.len()) }
}

/// A floor's top at its lowest and its highest, mm above the project's zero, to the hundredth.
pub(super) fn top_range(m: &Model, f: &Floor) -> Value {
    let (lo, hi) = m
        .floor_faces(f)
        .iter()
        .flat_map(|(ring, plane)| ring.iter().map(move |q| plane.at(*q)))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    json!([hundredth(lo), hundredth(hi)])
}

/// The established tools' shape editing, all at once: a floor's points and split lines given anew, as `edit_boundary`
/// gives an outline. Asked with neither, says what the shape is.
pub(super) fn edit_shape(s: &mut Session, p: &Value) -> R {
    let c = "edit_shape";
    let (id, f) = shaped_floor(c, s, p, &["id", "points", "lines", "absolute"])?;
    let m = &s.model;
    if absent(p.get("points")) && absent(p.get("lines")) {
        return Ok(shape_reply(m, id, &f));
    }
    let absolute = flag(c, p, "absolute")?;
    let given: Vec<PointIn> = shaped(c, p, "points", "a list of {at: [x, y], z, id?}")?.unwrap_or_default();
    let lines_in: Vec<LineIn> = shaped(c, p, "lines", "a list of {a: [x, y], b: [x, y], id?}")?.unwrap_or_default();
    let top = m.floor_top(&f);
    let old = &f.shape;
    let mut points = Vec::with_capacity(given.len());
    for x in given {
        let z = height(c, x.z.ok_or_else(|| bad(c, format!("the point at {:?} needs its height `z`", x.at)))?)?;
        let was = x.id.and_then(|i| old.points.iter().find(|o| o.id == i));
        let (pid, guid) = was.map_or((0, Guid::default()), |o| (o.id, o.guid));
        points.push(crate::model::ShapePoint { id: pid, guid, at: x.at, z: if absolute { z - top.at(x.at) } else { z } });
    }
    let lines: Vec<crate::model::SplitLine> = lines_in
        .into_iter()
        .map(|l| {
            let was = l.id.and_then(|i| old.lines.iter().find(|o| o.id == i));
            let (lid, guid) = was.map_or((0, Guid::default()), |o| (o.id, o.guid));
            crate::model::SplitLine { id: lid, guid, a: l.a, b: l.b }
        })
        .collect();
    loose_ends(m, &f, &mut points, &lines);
    let f = Floor { shape: crate::model::Shape { points, lines }, ..f };
    let reply = json!({"id": id, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Add Point: a point on a floor's top at `at`, `z` mm above where the top would be without its shape (with `absolute`,
/// at that elevation); with no `z`, at the height the top has there now. Within a millimetre of a point it has, that one.
pub(super) fn add_point(s: &mut Session, p: &Value) -> R {
    let c = "add_point";
    let (id, mut f) = shaped_floor(c, s, p, &["id", "at", "z", "absolute", "offset"])?;
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let z = match (num(c, p, "z")?, num(c, p, "offset")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `z` or `offset`, not both")),
        (None, Some(by)) => m.shape_height(&f, at) + by,
        (Some(z), None) if flag(c, p, "absolute")? => z - m.floor_top(&f).at(at),
        (Some(z), None) => z,
        (None, None) => m.shape_height(&f, at),
    };
    match f.shape.points.iter_mut().find(|x| x.at.dist(at) <= TOL) {
        Some(x) => x.z = z,
        None => f.shape.points.push(crate::model::ShapePoint { at, z, ..Default::default() }),
    }
    let reply = json!({"id": id, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Add Split Line: a line from `a` to `b` a floor's top folds along; an end that is no point of its and no corner becomes
/// a point, at the height the top has there now.
pub(super) fn add_split_line(s: &mut Session, p: &Value) -> R {
    let c = "add_split_line";
    let (id, mut f) = shaped_floor(c, s, p, &["id", "a", "b"])?;
    let m = &s.model;
    let line = crate::model::SplitLine { a: point_req(c, p, "a")?, b: point_req(c, p, "b")?, ..Default::default() };
    let mut points = f.shape.points.clone();
    loose_ends(m, &f, &mut points, std::slice::from_ref(&line));
    f.shape.points = points;
    f.shape.lines.push(line);
    let reply = json!({"id": id, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Falls: a floor's or flat roof's shape worked out from its drains and the least fall (`falls::falls`), given anew.
pub(super) fn falls(s: &mut Session, p: &Value) -> R {
    let c = "falls";
    let (id, f) = shaped_floor(c, s, p, &["id", "drains", "fall", "ridges"])?;
    let drains = points(c, p, "drains")?;
    let fall = num(c, p, "fall")?.ok_or_else(|| bad(c, "`fall`, the least fall in %, is required"))?;
    let ridges: Vec<[P2; 2]> = shaped(c, p, "ridges", "a list of lines [[x, y], [x, y]]")?.unwrap_or_default();
    if let Some(q) = ridges.iter().flatten().find(|q| !(q.0.is_finite() && q.1.is_finite() && q.0.abs().max(q.1.abs()) <= MAX_COORD)) {
        return Err(bad(c, format!("a ridge's end {q:?} is not a point in mm")));
    }
    let ridges: Vec<(P2, P2)> = ridges.into_iter().map(|[a, b]| (a, b)).collect();
    let out = crate::falls::falls(&f.boundary, &f.openings, &drains, fall, &ridges).map_err(|e| bad(c, e))?;
    let points: Vec<crate::model::ShapePoint> =
        out.drains.iter().chain(&out.points).map(|&(at, z)| crate::model::ShapePoint { at, z, ..Default::default() }).collect();
    let lines = out.lines.iter().map(|&(a, b)| crate::model::SplitLine { a, b, ..Default::default() }).collect();
    let f = Floor { shape: crate::model::Shape { points, lines }, ..f };
    let m = &s.model;
    // Every plane at least as steep as asked, its lowest corner a drain or an opening's corner a valley runs on from.
    let planes = m.shape_planes(&f).map_err(|e| bad(c, format!("the falls don't fold into planes: {e}")))?;
    let low = |q: P2| out.drains.iter().chain(&out.points).any(|(r, z)| r.dist(q) <= TOL && *z < 0.0);
    for (loops, plane) in &planes {
        let ring = loops.first().map(Vec::as_slice).unwrap_or_default();
        let steep = plane.g.length() * 100.0 >= fall - 1e-6;
        let lowest = ring.iter().copied().min_by(|a, b| plane.at(*a).total_cmp(&plane.at(*b)));
        if !steep || !lowest.is_some_and(low) {
            let q = geom::centroid(ring);
            return Err(bad(
                c,
                format!(
                    "round ({:.0}, {:.0}) the top can't fall {fall} % to a drain: add a drain there, or a ridge to part it off",
                    q.0, q.1
                ),
            ));
        }
    }
    let drains: Vec<Value> = out.drains.iter().map(|(at, z)| json!({"at": at, "z": z})).collect();
    let reply = json!({"id": id, "drains": drains, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Reset Shape: a floor's points and split lines all taken off; it's flat at its offset again.
pub(super) fn reset_shape(s: &mut Session, p: &Value) -> R {
    let c = "reset_shape";
    let (id, mut f) = shaped_floor(c, s, p, &["id"])?;
    f.shape = Default::default();
    put_shape(s, id, f.shape);
    Ok(json!({"id": id}))
}

/// `key` as JSON shaped like `T` (a list of at most `MAX_POINTS`), or none.
pub(super) fn shaped<T: serde::de::DeserializeOwned>(c: &str, p: &Value, key: &str, shape: &str) -> Result<Option<T>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) if v.as_array().is_none_or(|a| a.len() <= MAX_POINTS) => {
            serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`{key}` is {shape}: {e}")))
        }
        Some(_) => Err(bad(c, format!("`{key}` lists more than {MAX_POINTS}"))),
        None => Ok(None),
    }
}

/// Move a roof's wall-line ring outward by `d` (inward when negative), preserving winding and edge numbers.
/// A collapsing or reversed edge cannot carry the requested overhang; model validation checks the resulting outline too.
pub(crate) fn roof_eaves(ring: &[P2], d: f64) -> Option<Vec<P2>> {
    if d == 0.0 || ring.len() < 3 {
        return Some(ring.to_vec());
    }
    let grown: Vec<P2> = geom::grow(ring, if geom::area(ring) < 0.0 { -d } else { d }).into_iter().map(micron).collect();
    let kept = geom::ring_edges(ring).zip(geom::ring_edges(&grown)).all(|((p, q), (r, s))| (q - p).dot(s - r) > 0.0);
    (kept && grown.iter().all(|p| p.is_finite())).then_some(grown)
}

/// The footprint `roof` gives a roof on `level` by default, over the walls of the level below: their
/// outline, `overhang` mm past their outer faces, counter-clockwise; and its courtyards, the ones
/// `floor_outline` finds in those walls, `overhang` mm past their faces into each, clockwise; each
/// ring from its south-west corner. Over a courtyard too small to stay open past the overhang, the
/// roof runs on, as it does over rooms.
pub fn roof_footprint(m: &Model, level: impl Key, overhang: f64) -> Result<(Vec<P2>, Vec<Vec<P2>>), String> {
    let below = m.levels().into_iter().rev().find(|(_, l)| l.elevation < m.elevation(level) - TOL).map(|(id, _)| id);
    let below = below.ok_or_else(|| format!("{} has no level below to roof over; give `boundary`", level_name(m, level)))?;
    let (outline, loops) =
        floor_outline(m, below).ok_or_else(|| format!("no walls enclose an area on {}; give `boundary`", level_name(m, below)))?;
    // ponytail: the thickest wall on the level sets where the faces are; per edge if outlines mix wall types.
    let face = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Wall(w) if m.cut_by(w, below) => Some(m.thickness(w) / 2.0),
            _ => None,
        })
        .fold(0.0, f64::max);
    // How far the eaves are from the walls' centre lines: out from a ring running counter-clockwise,
    // in from one running clockwise.
    let d = face + overhang;
    // The courtyards that stay open past the overhang: moved in, one too small for it turns inside
    // out, its edges running back.
    // ponytail: one pinched shut only in the middle keeps its edges' ways and crosses itself; check
    // for crossings too if courtyards like that turn up.
    let courtyards = loops
        .iter()
        .filter_map(|l| {
            let c = geom::grow(l, d);
            let open = geom::ring_edges(l).zip(geom::ring_edges(&c)).all(|((p, q), (r, s))| (q - p).dot(s - r) > 0.0);
            open.then(|| tidy(&c))
        })
        .collect();
    Ok((tidy(&geom::grow(&outline, d)), courtyards))
}

pub(super) fn section(s: &mut Session, p: &Value) -> R {
    let c = "section";
    let (start, end, near, depth) = (point_req(c, p, "start")?, point_req(c, p, "end")?, num(c, p, "near")?, num(c, p, "depth")?);
    // 0 is its line, which a file leaves out: kept as none. A negative or NaN near is left for the model to refuse.
    let near = near.filter(|n| *n != 0.0);
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => s.model.free_view_name(s.model.language.word("Section"), true),
    };
    let m = &s.model;
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.section_types.contains_key(&t) => Some(t),
        Some(t) => return Err(bad(c, format!("there's no section type `{t}`; `section_type` lists them"))),
        None => None,
    };
    // A project that adopts the standard's annotation types gives a new section its adopted type.
    let type_name = type_name.or_else(|| m.adopt_dimension_types.then(|| m.adopted_section_type_name()).flatten());
    let t = type_name
        .as_ref()
        .and_then(|n| m.section_types.get(n))
        .or_else(|| crate::headings::default_section_type(&m.section_types).and_then(|n| m.section_types.get(n)))
        .cloned()
        .unwrap_or_default();
    let number = match string(c, p, "number")? {
        Some(n) => Some(n),
        None if t.numbering.mode == crate::headings::NumberingMode::Auto => {
            Some(t.numbering.next.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| m.next_section_number()))
        }
        None => None,
    };
    let v = Section {
        name: name.clone(),
        type_name: type_name.clone(),
        number: number.clone(),
        start,
        end,
        near,
        depth,
        crop: None,
        reference: None,
        mark: None,
        graphics: Graphics::default(),
        underlay: None,
    };
    let heading_text = m.section_heading_text(&v);
    let shown_type = type_name.or_else(|| crate::headings::default_section_type(&m.section_types).cloned());
    let id = s.model_mut().insert(Element::Section(v));
    Ok(json!({"id": id, "name": name, "number": number, "type": shown_type, "heading_text": heading_text}))
}

pub(super) fn elevation(s: &mut Session, p: &Value) -> R {
    let c = "elevation";
    let m = &s.model;
    let (near, depth, name, at) = (num(c, p, "near")?, num(c, p, "depth")?, string(c, p, "name")?, point_opt(c, p, "at")?);
    // 0 is its line, which a file leaves out: kept as none. A negative or NaN near is left for the model to refuse.
    let near = near.filter(|n| *n != 0.0);
    let facing = match string(c, p, "facing")? {
        Some(f) => Some(Facing::parse(&f).ok_or_else(|| bad(c, format!("`facing` is north, south, east or west, not `{f}`")))?),
        None => None,
    };
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.elevation_types.contains_key(&t) => Some(t),
        Some(t) => return Err(bad(c, format!("there's no elevation type `{t}`; `elevation_type` lists them"))),
        None => None,
    };
    // A project that adopts the standard's annotation types gives a new elevation its adopted type.
    let type_name = type_name.or_else(|| m.adopt_dimension_types.then(|| m.adopted_elevation_type_name()).flatten());
    let t = type_name
        .as_ref()
        .and_then(|n| m.elevation_types.get(n))
        .or_else(|| crate::headings::default_elevation_type(&m.elevation_types).and_then(|n| m.elevation_types.get(n)))
        .cloned()
        .unwrap_or_default();
    let number = string(c, p, "number")?;
    let shown_type = type_name.clone().or_else(|| crate::headings::default_elevation_type(&m.elevation_types).cloned());
    let nothing = || bad(c, "there are no walls or floors to look at; draw some, or give `start` and `end`");
    // The line it looks at: an element's edge, or one given.
    let reference = match (p.get("on").filter(|v| !v.is_null()), p.get("reference").filter(|v| !v.is_null())) {
        (Some(_), Some(_)) => return Err(bad(c, "give `on` or `reference`, not both")),
        (None, None) => None,
        (on, given) => {
            let at = at.ok_or_else(|| bad(c, "`at` [x, y] is required with `on` or `reference`: the side to look from"))?;
            let line = match (on, given) {
                (Some(on), _) => {
                    let g = serde_json::from_value::<Guid>(on.clone())
                        .map_err(|_| bad(c, format!("`on` is an element's id or GUID, not {on}")))?;
                    // The project's element, or a link's, in the model the views draw.
                    let seen = if s.model.elements.id(g).is_some() { Arc::clone(&s.model) } else { s.seen() };
                    let id = seen.elements.id(g).ok_or_else(|| bad(c, format!("there is no element {on}")))?;
                    let e = seen.elements.get(id).ok_or_else(|| bad(c, format!("there is no element {on}")))?;
                    crate::elevation::reference(&seen, id, at).ok_or_else(|| {
                        bad(
                            c,
                            format!("{} {id} has no straight edge to look at; pick a straight wall, a line or a slab's edge", e.category()),
                        )
                    })?
                }
                (None, Some(v)) => match v.as_array().map(Vec::as_slice) {
                    Some([a, b]) => point(a).zip(point(b)),
                    _ => None,
                }
                .ok_or_else(|| bad(c, format!("`reference` is a line [[x, y], [x, y]] in mm, got {v}")))?,
                (None, None) => return Err(bad(c, "give `on` or `reference`")),
            };
            if line.0.dist(line.1) <= TOL {
                return Err(bad(c, "`reference` has no length: give a line to look at"));
            }
            let line = (micron(line.0), micron(line.1));
            Some((line, crate::elevation::place(line, at)))
        }
    };
    if let Some((line, mid)) = reference {
        if facing.is_some() || p.get("start").is_some_and(|v| !v.is_null()) || p.get("end").is_some_and(|v| !v.is_null()) {
            return Err(bad(c, "an elevation on a reference looks square at it: leave out `facing`, `start` and `end`"));
        }
        let (start, end) =
            crate::elevation::new_line(line, mid).ok_or_else(|| bad(c, "`at` is on the reference; give a point beside it"))?;
        let name = name.unwrap_or_else(|| m.free_view_name(m.language.word("Elevation"), true));
        let number = number
            .clone()
            .or_else(|| if t.numbering.mode == crate::headings::NumberingMode::Auto { Some(m.next_elevation_number(&t)) } else { None });
        let v = Section {
            name: name.clone(),
            type_name: type_name.clone(),
            number: number.clone(),
            start: micron(start),
            end: micron(end),
            near,
            depth,
            crop: None,
            reference: Some([line.0, line.1]),
            mark: None,
            graphics: Graphics::default(),
            underlay: None,
        };
        let heading_text = m.elevation_heading_text(&v);
        let id = s.model_mut().insert(Element::Elevation(v));
        return Ok(json!({
            "id": id, "name": name, "number": number, "type": shown_type,
            "heading_text": heading_text, "at": mid, "reference": [line.0, line.1]
        }));
    }
    let lines: Vec<(String, P2, P2)> = match (point_opt(c, p, "start")?, point_opt(c, p, "end")?) {
        (Some(a), Some(b)) => vec![(name.unwrap_or_else(|| m.free_view_name(m.language.word("Elevation"), true)), a, b)],
        (None, None) => {
            let sides = match (facing, at) {
                (Some(f), _) => vec![f],
                (None, Some(q)) => vec![m.facing_from(q).ok_or_else(nothing)?],
                (None, None) => {
                    let there =
                        |f: &Facing| m.elements.values().any(|e| matches!(e, Element::Elevation(v) if v.name == m.language.word(f.name())));
                    let missing: Vec<Facing> = Facing::ALL.into_iter().filter(|f| !there(f)).collect();
                    if missing.is_empty() {
                        return Err(bad(c, "the four building elevations are there already"));
                    }
                    missing
                }
            };
            let mut lines = Vec::new();
            for f in sides {
                let (a, b) = m.elevation_line(f, at).ok_or_else(nothing)?;
                lines.push((name.clone().unwrap_or_else(|| m.free_view_name(m.language.word(f.name()), false)), a, b));
            }
            lines
        }
        _ => return Err(bad(c, "give both `start` and `end`, or neither")),
    };
    let m = s.model_mut();
    let made: Vec<(Id, String, Option<String>, String)> = lines
        .into_iter()
        .map(|(name, start, end)| {
            let number = number.clone().or_else(|| {
                if t.numbering.mode == crate::headings::NumberingMode::Auto { Some(m.next_elevation_number(&t)) } else { None }
            });
            let v = Section {
                name: name.clone(),
                type_name: type_name.clone(),
                number: number.clone(),
                start,
                end,
                near,
                depth,
                crop: None,
                reference: None,
                mark: None,
                graphics: Graphics::default(),
                underlay: None,
            };
            let heading_text = m.elevation_heading_text(&v);
            (m.insert(Element::Elevation(v)), name, number, heading_text)
        })
        .collect();
    match made.as_slice() {
        [(id, name, number, heading_text)] => Ok(json!({
            "id": id, "name": name, "number": number, "type": shown_type, "heading_text": heading_text
        })),
        _ => Ok(json!({
            "ids": made.iter().map(|(id, _, _, _)| *id).collect::<Vec<_>>(),
            "numbers": made.iter().map(|(_, _, n, _)| n).collect::<Vec<_>>(),
            "type": shown_type,
            "heading_texts": made.iter().map(|(_, _, _, h)| h).collect::<Vec<_>>()
        })),
    }
}

pub(super) fn detail_view(s: &mut Session, p: &Value) -> R {
    let c = "detail_view";
    only(c, p, &["parent", "view", "region", "scale", "name", "number"])?;
    let m = &s.model;
    // `parent` names the view it is a fragment of; `view` is taken too, as other commands name a view.
    let parent = match p.get("parent") {
        v if absent(v) => view_param(c, m, p, false)?,
        Some(v) => {
            let mut q = Map::new();
            q.insert("view".into(), v.clone());
            view_param(c, m, &Value::Object(q), false)?
        }
        None => view_param(c, m, p, false)?,
    };
    match m.elements.get(parent) {
        Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_)) => {}
        Some(Element::DetailView(_)) => {
            return Err(bad(c, "a detail of a detail isn't supported: its parent is a plan, a section or an elevation"));
        }
        _ => return Err(bad(c, format!("{} isn't a plan, a section or an elevation; only those have details", view_title(m, parent)))),
    }
    let region = match points(c, p, "region")?.as_slice() {
        [a, b] if a.0 < b.0 - TOL && a.1 < b.1 - TOL => [micron(*a), micron(*b)],
        _ => return Err(bad(c, "`region` is two corners, [[x, y], [x, y]], its south-west or bottom-left one first")),
    };
    // A detail is a fragment: no more than a quarter of what its parent shows.
    let parent_box = if m.plan_level(parent).is_some() {
        let pts = render::plan_extent(m, parent);
        pts.first().map(|&first| points_bounds(pts.iter().copied(), first))
    } else {
        let work = render::SectionWork::new(m);
        render::section_extent(m, &work, parent, 1.0, 1.0)
    };
    if let Some([lo, hi]) = parent_box {
        let area = |[a, b]: [P2; 2]| (b.0 - a.0).max(0.0) * (b.1 - a.1).max(0.0);
        let (small, whole) = (area(region), area([lo, hi]));
        if whole > 0.0 && small > whole / 4.0 {
            return Err(bad(
                c,
                format!("`region` is {:.0}% of what its parent shows; a detail is no more than a quarter of it", small / whole * 100.0),
            ));
        }
    }
    let scale = match p.get("scale") {
        v if absent(v) => 5.0,
        Some(v) => match v.as_f64() {
            Some(n) if (1.0..=50.0).contains(&n) => n,
            _ => return Err(bad(c, format!("`scale` is 1 to 50, the n of 1 : n, not {v}"))),
        },
        None => 5.0,
    };
    let number = match string(c, p, "number")? {
        Some(n) => n.trim().to_string(),
        None => {
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::DetailView(v) => Some(v.number.as_str()),
                    _ => None,
                })
                .collect();
            (1..).map(|n| format!("D-{n:02}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let name = match (string(c, p, "name")?, number.trim().is_empty()) {
        (Some(n), true) => n,
        (Some(n), false) => format!("{number} {n}"),
        (None, false) => number.clone(),
        (None, true) => m.language.word(msg!("Detail")).to_string(),
    };
    let parent_guid = m.guid(parent);
    let id = s.model_mut().insert(Element::DetailView(DetailView {
        name: name.clone(),
        parent: parent_guid,
        region,
        scale,
        number,
        mark: None,
        graphics: Graphics::default(),
    }));
    Ok(json!({"id": id, "name": name, "scale": scale, "parent": parent}))
}

/// The box round `pts`, whose first point is `first`.
pub(super) fn points_bounds(pts: impl Iterator<Item = P2>, first: P2) -> [P2; 2] {
    let (lo, hi) = pts.fold((first, first), |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1))));
    [lo, hi]
}

pub(super) fn crop(s: &mut Session, p: &Value) -> R {
    let c = "crop";
    let m = &s.model;
    let view = view_param(c, m, p, true)?;
    // Some(corners), or Some(None) to uncrop; none: to what the view shows now.
    let region = match p.get("region") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(_) => match points(c, p, "region")?.as_slice() {
            [a, b] => Some(Some([*a, *b])),
            _ => return Err(bad(c, "`region` is two corners, [[x, y], [x, y]]")),
        },
    };
    match m.elements.get(view) {
        Some(Element::Level(_) | Element::PlanView(_)) => {
            let name = m.view_name(view).unwrap_or_default();
            let crop = match region {
                Some(r) => r,
                None => {
                    let pts = render::plan_shows(m, view);
                    let first = *pts.first().ok_or_else(|| bad(c, format!("{name} shows nothing to crop to")))?;
                    let (lo, hi) =
                        pts.iter().fold((first, first), |(lo, hi), q| (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1))));
                    Some([micron(lo - P2(1000.0, 1000.0)), micron(hi + P2(1000.0, 1000.0))])
                }
            };
            if let Some(Element::Level(Level { crop: slot, .. }) | Element::PlanView(PlanView { crop: slot, .. })) =
                s.model_mut().elements.get_mut(view)
            {
                *slot = crop;
            }
            Ok(json!({"view": view, "crop": crop}))
        }
        Some(Element::Section(v) | Element::Elevation(v)) => {
            let mut v = v.clone();
            // How far along the line its start moves.
            let mut shift = 0.0;
            match region {
                Some(Some([a, b])) => {
                    if !(a.0 < b.0 - TOL && a.1 < b.1 - TOL) {
                        return Err(bad(
                            c,
                            "a crop region runs from its bottom left corner to its top right one (in a plan, south-west to north-east)",
                        ));
                    }
                    // Its line runs between the region's sides.
                    let u = (v.end - v.start).unit();
                    (v.start, v.end, v.crop, shift) = (micron(v.start + u * a.0), micron(v.start + u * b.0), Some([a.1, b.1]), a.0);
                }
                Some(None) => v.crop = None,
                None => v.crop = Some(render::section_heights(m, view)),
            }
            let crop = v.crop;
            // An elevation's mark stays where it stands while its line changes under it.
            if (shift != 0.0 || region.is_some_and(|r| r.is_some()))
                && let Some(Element::Elevation(old)) = m.elements.get(view)
            {
                v.mark = Some(micron(crate::elevation::mark(old)));
            }
            view_line(s.model_mut(), view, v, shift);
            Ok(json!({"view": view, "crop": crop}))
        }
        _ => Err(bad(c, format!("{} isn't a plan, a section or an elevation; only those crop", view_title(m, view)))),
    }
}

/// Section or elevation `view` becomes `v`, its start having moved `shift` mm along its line: what's noted in the view
/// keeps its spot over the model.
pub(super) fn view_line(m: &mut Model, view: Id, v: Section, shift: f64) {
    let guid = m.guid(view);
    if let Some(Element::Section(old) | Element::Elevation(old)) = m.elements.get_mut(view) {
        *old = v;
    }
    if shift == 0.0 {
        return;
    }
    for e in m.elements.values_mut() {
        match e {
            Element::Text(n) if n.view == guid => {
                n.at.0 -= shift;
                if let Some(l) = &mut n.leader {
                    l.0 -= shift;
                }
            }
            Element::Spot(sp) if sp.view == guid => sp.at.0 -= shift,
            _ => {}
        }
    }
}

/// The plan, section or elevation `p` names, the views that have a scale and a detail level.
pub(super) fn scaled_view(c: &str, m: &Model, p: &Value) -> Result<Id, String> {
    let view = view_param(c, m, p, false)?;
    match m.elements.get(view) {
        Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_) | Element::DetailView(_)) => Ok(view),
        _ => Err(bad(c, format!("{} isn't a plan, a section, an elevation or a detail; only those have one", view_title(m, view)))),
    }
}

/// View `view`'s graphics changed by `f`, when it makes a difference: the model stays as it was otherwise, so no undo step.
pub(super) fn change_graphics(s: &mut Session, view: impl Key, f: impl Fn(&mut Graphics)) {
    let mut g = graphics::graphics_of(&s.model, view).cloned().unwrap_or_default();
    let was = g.clone();
    f(&mut g);
    if g != was {
        set_graphics(s.model_mut(), view, g);
    }
}

/// The scale `p` asks for, 1 : n, if it does: a view always has one, so null is refused.
pub(super) fn scale_param(c: &str, p: &Value) -> Result<Option<f64>, String> {
    match p.get("scale") {
        None => Ok(None),
        Some(v) => match v.as_f64() {
            Some(n) if graphics::SCALES.contains(&n) => Ok(Some(n)),
            _ => {
                let (lo, hi) = (graphics::SCALES.start(), graphics::SCALES.end());
                let none = if v.is_null() {
                    ": a view always has a scale (1 : 100, or 1/8\" = 1'-0\" in feet and inches, until it is given one)"
                } else {
                    ""
                };
                Err(bad(c, format!("`scale` is the n of 1 : n, from {lo} to {hi}, not {v}{none}")))
            }
        },
    }
}

/// The detail level `p` asks for, if it does.
pub(super) fn detail_param(c: &str, p: &Value) -> Result<Option<graphics::Detail>, String> {
    match p.get("detail") {
        v if absent(v) => Ok(None),
        Some(v) => Ok(Some(
            v.as_str().and_then(graphics::Detail::parse).ok_or_else(|| bad(c, format!("`detail` is coarse, medium or fine, not {v}")))?,
        )),
        None => Ok(None),
    }
}

/// The visual style `p` asks for, as `key` gives it, if it does.
pub(super) fn style_param(c: &str, p: &Value, key: &str) -> Result<Option<graphics::VisualStyle>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => Ok(Some(
            v.as_str()
                .and_then(graphics::VisualStyle::parse)
                .ok_or_else(|| bad(c, format!("`{key}` is shaded, hidden_line or wireframe, not {v}")))?,
        )),
        None => Ok(None),
    }
}

/// An error unless view `view` may set what `group` holds: its template, if it controls that, sets it.
pub(super) fn own_to_set(c: &str, m: &Model, view: impl Key, group: Group, what: &str) -> Result<(), String> {
    not_dependent(c, m, view, what)?;
    match graphics::graphics_of(m, view).and_then(|g| g.controlled_by(m, group)) {
        Some(t) => {
            Err(bad(c, format!("its {what} follow view template `{t}`; change the template, or `template: null` to stop following it")))
        }
        None => Ok(()),
    }
}

/// Revit's Duplicate View: a new plan view of the same level, or an independent section or elevation (see the catalog entry).
pub(super) fn duplicate_view(s: &mut Session, p: &Value) -> R {
    let c = "duplicate_view";
    let m = &s.model;
    let view = view_param(c, m, p, false)?;
    let source = m.guid(view);
    let mode = string(c, p, "mode")?.unwrap_or_else(|| "duplicate".into());
    if !matches!(mode.as_str(), "duplicate" | "detailing" | "dependent") {
        return Err(bad(c, format!("`mode` is duplicate, detailing or dependent, not `{mode}`")));
    }
    if matches!(m.elements.get(view), Some(Element::Section(_))) && mode != "duplicate" {
        return Err(bad(c, "sections support only `mode: duplicate`; annotation copying and dependent sections aren't supported"));
    }
    if matches!(m.elements.get(view), Some(Element::Elevation(_))) && mode != "duplicate" {
        return Err(bad(c, "elevations support only `mode: duplicate`; annotation copying and dependent elevations aren't supported"));
    }
    let from = m.plan_view(view);
    if mode == "dependent" && from.is_some_and(|v| v.parent.is_some()) {
        return Err(bad(c, format!("{} is a dependent view, which has none of its own: make it of its parent", view_title(m, view))));
    }
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(if mode == "dependent" { msg!("Dependent") } else { "Copy" });
            m.free_view_name(&format!("{} {word}", view_title(m, view)), true)
        }
    };
    if let Some(Element::Section(section)) = m.elements.get(view) {
        let mut new = section.clone();
        new.name = name.clone();
        let id = s.model_mut().insert(Element::Section(new));
        return Ok(json!({"id": id, "name": name, "annotations": 0}));
    }
    if let Some(Element::Elevation(elevation)) = m.elements.get(view) {
        let mut new = elevation.clone();
        new.name = name.clone();
        let id = s.model_mut().insert(Element::Elevation(new));
        return Ok(json!({"id": id, "name": name, "annotations": 0}));
    }
    let Some(level) = m.plan_level(view).map(|l| m.guid(l)) else {
        return Err(bad(
            c,
            format!(
                "{} isn't a plan, a section or an elevation: schedules, sheets and the 3D view aren't duplicated yet",
                view_title(m, view)
            ),
        ));
    };
    // What it starts as: the settings the source is drawn with, a dependent's being its parent's.
    let held = m.elements.get(m.plan_source(view));
    let (view_range, graphics, section_box) = match held {
        Some(Element::Level(l)) => (l.view_range, l.graphics.clone(), l.section_box),
        Some(Element::PlanView(v)) => (v.view_range, v.graphics.clone(), v.section_box),
        _ => Default::default(),
    };
    let dependent = mode == "dependent";
    let new = PlanView {
        level,
        name: name.clone(),
        view_range: if dependent { Default::default() } else { view_range },
        crop: m.crop_of(view),
        graphics: if dependent { Graphics::default() } else { graphics },
        parent: dependent.then_some(source),
        section_box: section_box && !dependent,
        // Its underlay as the view's own: a duplicate shows what the source does under it.
        underlay: crate::underlay::of(m, view).cloned(),
    };
    // With detailing, what is annotated in the source itself (not in its parent) is copied into the new view.
    let notes: Vec<Element> =
        m.elements.values().filter(|e| mode == "detailing" && m.annotation_plan(e) == Some(source)).cloned().collect();
    let m = s.model_mut();
    let id = m.insert(Element::PlanView(new));
    let guid = m.guid(id);
    let copied = notes.len();
    for mut e in notes {
        match &mut e {
            Element::Dimension(d) => d.view = Some(guid),
            Element::Tag(t) => t.view = Some(guid),
            Element::Text(n) => n.view = guid,
            Element::NorthArrow(n) => n.view = guid,
            Element::Spot(sp) => sp.view = guid,
            Element::DetailLine(l) => l.view = guid,
            Element::FilledRegion(r) => r.view = guid,
            Element::DetailGroup(g) => g.view = guid,
            Element::RepeatingDetail(r) => r.view = guid,
            _ => {}
        }
        m.insert(e);
    }
    Ok(json!({"id": id, "name": name, "level": m.elements.id(level), "annotations": copied}))
}

/// An error unless view `view` is no dependent view: it follows its parent in its view range and graphics (`what` it was
/// asked to change among them).
pub(super) fn not_dependent(c: &str, m: &Model, view: impl Key, what: &str) -> Result<(), String> {
    match m.plan_view(view).and_then(|v| v.parent) {
        Some(p) => Err(bad(
            c,
            format!(
                "{} is a dependent view: it follows its parent, `{}`, in its {what}; change them there",
                view_title(m, view),
                view_title(m, p)
            ),
        )),
        None => Ok(()),
    }
}

pub(super) fn underlay_cmd(s: &mut Session, p: &Value) -> R {
    use crate::underlay::{self, Underlay};
    let c = "underlay";
    only(
        c,
        p,
        &["view", "source", "on", "color", "fills", "hide_annotation", "front", "offset", "move", "angle", "rotate", "about", "reset"],
    )?;
    let m = &s.model;
    let view = view_param(c, m, p, false)?;
    if underlay::kind(m, view).is_none() {
        return Err(bad(c, format!("{} isn't a plan, a section or an elevation; only those show an underlay", view_title(m, view))));
    }
    let mut u = underlay::of(m, view).cloned();
    match p.get("source") {
        None => {}
        Some(Value::Null) => u = None,
        Some(v) => {
            let source = view_param(c, m, &json!({"view": v}), false)?;
            if source == view {
                return Err(bad(c, format!("{} can't be its own underlay: pick another view", view_title(m, view))));
            }
            if underlay::kind(m, source).is_none() {
                return Err(bad(c, format!("{} isn't a plan, a section or an elevation, which an underlay is", view_title(m, source))));
            }
            let g = m.guid(source);
            match &mut u {
                Some(u) => {
                    u.view = g;
                    u.on = true;
                }
                None => u = Some(Underlay::of(g)),
            }
        }
    }
    let settings = ["on", "color", "fills", "hide_annotation", "front", "offset", "move", "angle", "rotate", "about", "reset"];
    if let Some(key) = settings.iter().find(|k| !absent(p.get(**k))) {
        let Some(u) = u.as_mut() else {
            return Err(bad(c, format!("{} has no underlay to set `{key}` of: give it a `source` first", view_title(m, view))));
        };
        if !absent(p.get("on")) {
            u.on = flag(c, p, "on")?;
        }
        if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
            u.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
        }
        u.fills = flag_or(c, p, "fills", u.fills)?;
        u.hide_annotation = flag_or(c, p, "hide_annotation", u.hide_annotation)?;
        u.front = flag_or(c, p, "front", u.front)?;
        if flag(c, p, "reset")? {
            u.offset = P2(0.0, 0.0);
            u.angle = 0.0;
        }
        if let Some(o) = point_opt(c, p, "offset")? {
            u.offset = micron(o);
        }
        if let Some(a) = num(c, p, "angle")? {
            u.angle = underlay::normal(a);
        }
        if let Some(d) = point_opt(c, p, "move")? {
            let o = u.offset + d;
            if o.0.abs() > MAX_COORD || o.1.abs() > MAX_COORD {
                return Err(bad(c, format!("moved by {d:?} the underlay would lie out of reach (within {MAX_COORD} mm each way)")));
            }
            u.offset = micron(o);
        }
        match (num(c, p, "rotate")?, point_opt(c, p, "about")?) {
            (Some(by), about) => {
                let about = match about {
                    Some(a) => a,
                    None => underlay::origin(m, view).unwrap_or_default(),
                };
                u.turned(by, about);
                u.offset = micron(u.offset);
                if u.offset.0.abs() > MAX_COORD || u.offset.1.abs() > MAX_COORD {
                    return Err(bad(c, "turned so, the underlay would lie out of reach: turn it about a nearer point"));
                }
            }
            (None, Some(_)) => return Err(bad(c, "`about` is the point `rotate` turns about: give `rotate` too")),
            (None, None) => {}
        }
    }
    if underlay::of(m, view) != u.as_ref()
        && let Some(slot) = s.model_mut().elements.get_mut(view).and_then(underlay::slot)
    {
        *slot = u;
    }
    let m = &s.model;
    let said = underlay::of(m, view).map(|u| {
        let source = m.elements.id(u.view);
        json!({
            "source": source, "source_name": source.and_then(|v| m.view_name(v)), "on": u.on,
            "color": format!("#{:02x}{:02x}{:02x}", u.color[0], u.color[1], u.color[2]),
            "fills": u.fills, "hide_annotation": u.hide_annotation, "front": u.front,
            "offset": u.offset, "angle": u.angle, "missing": underlay::missing(m, view),
        })
    });
    Ok(json!({"view": view, "name": m.view_name(view), "underlay": said}))
}

pub(super) fn view_scale(s: &mut Session, p: &Value) -> R {
    let c = "scale";
    let view = scaled_view(c, &s.model, p)?;
    if let Some(scale) = scale_param(c, p)? {
        if matches!(s.model.elements.get(view), Some(Element::DetailView(_))) {
            // A detail's scale is its own: 1 : 1 to 1 : 50, as `detail_view` makes it.
            if !(1.0..=50.0).contains(&scale) {
                return Err(bad(c, format!("a detail's scale is 1 to 50, not 1 : {scale}")));
            }
            if let Some(Element::DetailView(v)) = s.model_mut().elements.get_mut(view) {
                v.scale = scale;
            }
        } else {
            own_to_set(c, &s.model, view, Group::Scale, "scale")?;
            change_graphics(s, view, |g| g.scale = Some(scale));
        }
        // Its viewports on sheets follow, when one has their scale to take: a view that already has this
        // scale leaves the model as it was, and is no undo step.
        if sheet::follows_scale(&s.model, view, scale) {
            sheet::follow_scale(s.model_mut(), view, scale);
        }
    }
    let m = &s.model;
    let now = graphics::scale_of(m, view);
    Ok(json!({"view": view, "name": m.view_name(view), "scale": now}))
}

pub(super) fn visual_style(s: &mut Session, p: &Value) -> R {
    let c = "visual_style";
    let m = &s.model;
    // The default 3D view, unless another is named; it is made when something first changes in it.
    let view = match p.get("view") {
        v if absent(v) => m.default_3d(),
        Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D") => m.default_3d(),
        Some(_) => Some(view_param(c, m, p, false)?),
        None => m.default_3d(),
    };
    if let Some(v) = view.filter(|v| !matches!(m.elements.get(v), Some(Element::View3D(_)))) {
        return Err(bad(c, format!("{} isn't a 3D view; only those have a visual style", view_title(m, v))));
    }
    let style = style_param(c, p, "style")?;
    if let (Some(_), Some(v)) = (style, view) {
        own_to_set(c, m, v, Group::Style, "visual style")?;
    }
    let has =
        |view: Option<Id>, m: &Model| view.and_then(|v| graphics::graphics_of(m, v)).map_or_else(Default::default, |g| g.resolved(m).style);
    let view = match (style, view) {
        (Some(style), view) if style != has(view, m) => {
            let v = view.unwrap_or_else(|| s.model_mut().insert(Element::View3D(View3D::default_view())));
            change_graphics(s, v, |g| g.style = style);
            Some(v)
        }
        (_, view) => view,
    };
    Ok(json!({"view": view, "style": has(view, &s.model)}))
}

pub(super) fn view_detail(s: &mut Session, p: &Value) -> R {
    let c = "detail";
    // A 3D view's (F8: which of a family's forms it draws): `{3D}` is the default 3D view, made when its level first changes.
    let three_d = match p.get("view") {
        Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D") => Some(s.model.default_3d()),
        Some(_) => view_param(c, &s.model, p, false).ok().filter(|v| matches!(s.model.elements.get(v), Some(Element::View3D(_)))).map(Some),
        None => None,
    };
    if let Some(view) = three_d {
        let level = detail_param(c, p)?;
        if let (Some(_), Some(v)) = (level, view) {
            own_to_set(c, &s.model, v, Group::Detail, "detail level")?;
        }
        let has = |view: Option<Id>, m: &Model| {
            view.and_then(|v| graphics::graphics_of(m, v)).map_or_else(Default::default, |g| g.resolved(m).detail)
        };
        let view = match (level, view) {
            (Some(level), view) if level != has(view, &s.model) => {
                let v = view.unwrap_or_else(|| s.model_mut().insert(Element::View3D(View3D::default_view())));
                change_graphics(s, v, |g| g.detail = level);
                Some(v)
            }
            (_, view) => view,
        };
        let m = &s.model;
        return Ok(json!({"view": view, "name": view.and_then(|v| m.view_name(v)), "detail": has(view, m)}));
    }
    let view = scaled_view(c, &s.model, p)?;
    if let Some(level) = detail_param(c, p)? {
        own_to_set(c, &s.model, view, Group::Detail, "detail level")?;
        change_graphics(s, view, |g| g.detail = level);
    }
    let m = &s.model;
    let now = graphics::graphics_of(m, view).map(|g| g.resolved(m).detail).unwrap_or_default();
    Ok(json!({"view": view, "name": m.view_name(view), "detail": now}))
}

pub(super) fn stair_storeys(s: &mut Session, p: &Value) -> R {
    let c = "stair_storeys";
    only(c, p, &["id"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    let storeys = m.storeys(st);
    if !st.multistorey || storeys.len() < 2 {
        return Err(bad(c, format!("stair {id} climbs one storey: there is nothing to separate")));
    }
    let levels: Vec<Guid> = storeys.iter().map(|(g, ..)| *g).collect();
    let mut each: Vec<Stair> = Vec::new();
    for (i, (level, _, _)) in storeys.iter().enumerate() {
        let top = levels.get(i + 1).copied().or(st.top_level);
        let last = i + 1 == storeys.len();
        each.push(Stair {
            level: *level,
            top_level: top,
            multistorey: false,
            base_offset: if i == 0 { st.base_offset } else { 0.0 },
            top_offset: if last { st.top_offset } else { 0.0 },
            ..st.clone()
        });
    }
    let mut made = Vec::new();
    let mut it = each.into_iter();
    if let (Some(first), Some(Element::Stair(old))) = (it.next(), s.model_mut().elements.get_mut(id)) {
        *old = first;
    }
    for st in it {
        made.push(s.model_mut().insert(Element::Stair(st)));
    }
    Ok(json!({"id": id, "made": made}))
}

pub(super) fn stair_display(s: &mut Session, p: &Value) -> R {
    let c = "stair_display";
    let view = scaled_view(c, &s.model, p)?;
    let by_type = match p.get("by_type") {
        v if absent(v) => false,
        _ => flag(c, p, "by_type")?,
    };
    let given: Vec<(&str, &Value)> =
        ["below", "same", "above"].into_iter().filter_map(|k| p.get(k).filter(|v| !v.is_null()).map(|v| (k, v))).collect();
    if by_type || !given.is_empty() {
        own_to_set(c, &s.model, view, Group::Categories, "stair display")?;
    }
    if by_type {
        change_graphics(s, view, |g| g.stairs = None);
    } else if !given.is_empty() {
        let was = graphics::graphics_of(&s.model, view).and_then(|g| g.stairs).unwrap_or_default();
        let mut all = serde_json::to_value(was).map_err(|e| bad(c, e))?;
        for (k, v) in given {
            all[k] = v.clone();
        }
        let now: crate::model::PlanShows = serde_json::from_value(all).map_err(|_| {
            bad(c, "`below`, `same` and `above` are each break_visible_hidden, no_break_visible, below_visible, above_visible, no_break_hidden, above_hidden, below_hidden, break_all_visible, break_hidden_visible or not_shown")
        })?;
        change_graphics(s, view, |g| g.stairs = Some(now));
    }
    let m = &s.model;
    let now = graphics::graphics_of(m, view).and_then(|g| g.resolved(m).stairs);
    Ok(json!({"view": view, "name": m.view_name(view), "stairs": now.map_or(json!("by type"), |w| json!(w))}))
}

/// What to call element `id` in a message: a view's or a sheet's name, else its category and id.
pub(super) fn view_title(m: &Model, id: impl Key) -> String {
    match (m.view_name(id), m.sheet(id)) {
        (Some(n), _) => n.to_string(),
        (_, Some(sh)) => format!("sheet {}", sh.number),
        _ => format!("{} {}", m.elements.get(id).map_or("element", Element::category), m.shown(id)),
    }
}

pub(super) fn new_sheet(s: &mut Session, p: &Value) -> R {
    let c = "sheet";
    let m = &s.model;
    let number = match string(c, p, "number")? {
        Some(n) => n,
        None => {
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::Sheet(sh) => Some(sh.number.as_str()),
                    _ => None,
                })
                .collect();
            (101..).map(|n| format!("A{n}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let name = string(c, p, "name")?.unwrap_or_else(|| m.language.word(msg!("Unnamed")).into());
    let size = string(c, p, "size")?.map_or_else(|| "A3".into(), |z| z.trim().to_ascii_uppercase());
    let orientation = match p.get("orientation") {
        Some(v) if !matches!(v, Value::Null) => sheet_orientation(c, v)?,
        _ => SheetOrientation::Landscape,
    };
    let title_block = match p.get("title_block") {
        v if absent(v) => String::new(),
        Some(v) => sheet_title_block(c, v)?,
        None => String::new(),
    };
    let fields = match p.get("fields") {
        v if absent(v) => BTreeMap::new(),
        Some(v) => field_values(c, "fields", v, &BTreeMap::new())?,
        None => BTreeMap::new(),
    };
    let id = s.model_mut().insert(Element::Sheet(Sheet { number: number.clone(), name, size, orientation, title_block, fields }));
    Ok(json!({"id": id, "number": number}))
}

/// A sheet's `orientation` as `sheet` and `modify` take it: `landscape` (the default) or `portrait`.
pub(super) fn sheet_orientation(c: &str, v: &Value) -> Result<SheetOrientation, String> {
    match v {
        Value::Null => Ok(SheetOrientation::Landscape),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "landscape" => Ok(SheetOrientation::Landscape),
            "portrait" => Ok(SheetOrientation::Portrait),
            _ => Err(bad(c, format!("`orientation` is landscape or portrait, not {v}"))),
        },
        _ => Err(bad(c, format!("`orientation` is landscape or portrait, not {v}"))),
    }
}

/// A sheet's `title_block` as `sheet` and `modify` take it: `""` or true the built-in one, `none` in any case or false none
/// at all ([`crate::titleblock::NONE`]), else the name of a title block of the project's (`Model::check` sees it's there).
pub(super) fn sheet_title_block(c: &str, v: &Value) -> Result<String, String> {
    use crate::titleblock::{NONE, means_none};
    match v {
        Value::Bool(true) => Ok(String::new()),
        Value::Bool(false) => Ok(NONE.into()),
        Value::String(n) if means_none(n) => Ok(NONE.into()),
        Value::String(n) => Ok(n.trim().to_string()),
        _ => Err(bad(
            c,
            format!("`title_block` is a title block's name, \"\" (or true) for the built-in one or \"{NONE}\" (or false), not {v}"),
        )),
    }
}

/// `v`, fields' values by key (`{KEY: text or null}`), over `old`: each key uppercase, a null taking the key's value away.
pub(super) fn field_values(c: &str, key: &str, v: &Value, old: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    let o = v.as_object().ok_or_else(|| bad(c, format!("`{key}` is {{KEY: text or null}}, not {v}")))?;
    let mut out = old.clone();
    for (k, x) in o {
        if !crate::titleblock::valid_key(k) {
            return Err(bad(c, format!("`{k}` isn't a field's key: letters, digits and `_`, starting with a letter")));
        }
        let k = k.to_ascii_uppercase();
        match x {
            Value::Null => {
                out.remove(&k);
            }
            Value::String(t) => {
                out.insert(k, t.clone());
            }
            Value::Number(n) => {
                out.insert(k, n.to_string());
            }
            _ => return Err(bad(c, format!("`{key}`'s `{k}` is text, or null to clear it, not {x}"))),
        }
    }
    Ok(out)
}

pub(super) fn title_values(s: &mut Session, p: &Value) -> R {
    let c = "title_values";
    only(c, p, &["values"])?;
    match p.get("values") {
        v if absent(v) => {}
        Some(Value::Object(given)) => {
            // A field of the project's information (CLIENT, PROJECT_NUMBER, …) goes to it, where title blocks read it; any other
            // key is a title value.
            let (mut info, mut rest) = (Vec::new(), Map::new());
            for (k, v) in given {
                match (crate::project_info::field_of_key(k), v) {
                    (Some(f), Value::Null) => info.push((f, String::new())),
                    (Some(f), Value::String(t)) => info.push((f, t.trim().to_string())),
                    (Some(_), v) => return Err(bad(c, format!("`values`: `{k}` is text or null, not {v}"))),
                    (None, v) => {
                        rest.insert(k.clone(), v.clone());
                    }
                }
            }
            let values = field_values(c, "values", &Value::Object(rest), &s.model.title_values)?;
            if values != s.model.title_values {
                s.model_mut().title_values = values;
            }
            for (f, v) in info {
                if s.model.project_info().and_then(|(_, i)| i.get(f)).unwrap_or("") != v {
                    s.model_mut().set_info(f, v);
                }
            }
        }
        Some(v) => {
            field_values(c, "values", v, &s.model.title_values)?;
        }
        None => {}
    }
    let mut all = s.model.title_values.clone();
    all.extend(s.model.info_title_values().into_iter().filter(|(_, v)| !v.is_empty()));
    Ok(json!({"values": all}))
}

pub(super) fn title_block(s: &mut Session, p: &Value) -> R {
    use crate::titleblock::{self, TitleBlock};
    let c = "title_block";
    only(
        c,
        p,
        &[
            "name",
            "like",
            "starter",
            "rename",
            "delete",
            "path",
            "units",
            "width",
            "height",
            "font",
            "drawing_area",
            "template_border",
            "sizes",
            "lines",
            "fills",
            "logos",
            "texts",
            "fields",
        ],
    )?;
    // A starter, by name: a ready-made title block, its labels in the project's language, to start from.
    let starter = match string(c, p, "starter")? {
        None => None,
        Some(n) => {
            let made = crate::title_starters::make(&n, s.model.language).ok_or_else(|| {
                bad(c, format!("there's no starter `{n}`; the starters are {}", crate::title_starters::names().join(", ")))
            })?;
            Some((n.trim().to_string(), made))
        }
    };
    let name = match (name_param(c, p, "name")?, &starter) {
        (Some(name), _) => name,
        (None, Some((n, _))) => {
            crate::title_starters::names().into_iter().find(|s| s.eq_ignore_ascii_case(n)).map_or_else(|| n.clone(), str::to_string)
        }
        (None, None) => {
            let auto: Map<String, Value> = titleblock::AUTO.iter().map(|(k, what)| ((*k).to_string(), json!(what))).collect();
            return Ok(json!({
                "title_blocks": s.model.title_blocks,
                "values": s.model.title_values,
                "auto": auto,
                "starters": crate::title_starters::names(),
            }));
        }
    };
    if flag(c, p, "delete")? {
        let m = &s.model;
        if !m.title_blocks.contains_key(&name) {
            return Err(bad(c, format!("there's no title block `{name}`")));
        }
        if let Some(sh) = m.elements.values().find_map(|e| match e {
            Element::Sheet(sh) if sh.title_block == name => Some(sh),
            _ => None,
        }) {
            return Err(bad(c, format!("sheet {} is drawn with `{name}`; give it another title block first", sh.number)));
        }
        s.model_mut().title_blocks.remove(&name);
        prune_images(s.model_mut());
        return Ok(json!({"deleted": name}));
    }
    let m = &s.model;
    let like = name_param(c, p, "like")?;
    if starter.is_some() && like.is_some() {
        return Err(bad(c, "`starter` and `like` both say what to start from; give one"));
    }
    let mut t = match (m.title_blocks.get(&name), like, starter) {
        (Some(_), _, Some(_)) => {
            return Err(bad(
                c,
                format!("there's already a title block `{name}`; give the starter another `name`, or change that one without `starter`"),
            ));
        }
        (Some(t), ..) => t.clone(),
        (None, Some(like), _) => {
            m.title_blocks.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no title block `{like}` to start from")))?
        }
        (None, None, Some((_, made))) => made,
        (None, None, None) => TitleBlock::default(),
    };
    let mut notes = Vec::new();
    let mut left_out = BTreeMap::new();
    if let Some(path) = string(c, p, "path")? {
        let units = match string(c, p, "units")? {
            None => None,
            Some(u) if u.trim().eq_ignore_ascii_case("auto") => None,
            Some(u) => Some(cloud::unit(&u).ok_or_else(|| bad(c, format!("`units` is auto, mm, cm, m, in or ft, not {u}")))?),
        };
        let (bytes, read_notes) = read_dxf_file(s, &path).map_err(|e| bad(c, e))?;
        notes = read_notes;
        let titleblock::Read { title_block: read, left_out: out, note } =
            titleblock::read_dxf(&bytes, units).map_err(|e| bad(c, format!("{path}: {e}")))?;
        notes.extend(note);
        if read.lines.is_empty() && read.fills.is_empty() && read.texts.is_empty() {
            return Err(bad(c, format!("{path} draws nothing in its model space; draw the title block there, at full size")));
        }
        // The fields it had keep their labels, whose and defaults where the drawing still names them.
        let fields = read.fields.iter().map(|f| t.field(&f.key).cloned().unwrap_or_else(|| f.clone())).collect();
        t = TitleBlock {
            fields,
            drawing_area: t.drawing_area,
            template_border: t.template_border,
            sizes: t.sizes.clone(),
            logos: t.logos.clone(),
            ..read
        };
        left_out = out;
    } else if p.get("units").is_some() {
        return Err(bad(c, "`units` is the unit of the DXF `path` names"));
    }
    // What's given goes over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e))?;
    if let Some(o) = v.as_object_mut() {
        for key in ["width", "height", "font", "drawing_area", "template_border", "sizes", "lines", "fills", "texts", "fields"] {
            match p.get(key) {
                None => {}
                Some(Value::Null) => {
                    o.remove(key);
                }
                Some(x) => {
                    o.insert(key.into(), x.clone());
                }
            }
        }
    }
    let mut t: TitleBlock = serde_json::from_value(v).map_err(|e| bad(c, e))?;
    for f in &mut t.fields {
        f.key = f.key.trim().to_ascii_uppercase();
    }
    // Each paper once, as the sheets name it.
    let mut papers: Vec<String> = Vec::new();
    for z in &t.sizes {
        let z = crate::model::paper_name(z);
        if !papers.contains(&z) {
            papers.push(z);
        }
    }
    t.sizes = papers;
    let m = s.model_mut();
    // Its logos: the project's pictures by id, or files read in; each a picture, a place and a size.
    if let Some(v) = p.get("logos") {
        t.logos = logos_param(c, m, v)?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.title_blocks.contains_key(&to) {
                return Err(bad(c, format!("there's already a title block `{to}`")));
            }
            m.title_blocks.remove(&name);
            rename_entry(m, &LibKind::TitleBlock, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    let undefined = t.undefined();
    if m.title_blocks.get(&name) != Some(&t) {
        m.title_blocks.insert(name.clone(), t.clone());
    }
    // A paper another title block lists too: of the two, the one named first is drawn on sheets that name none.
    for z in &t.sizes {
        if let Some((other, _)) =
            m.title_blocks.iter().find(|(n, o)| **n != name && o.sizes.iter().any(|x| crate::model::paper_name(x) == *z))
        {
            notes.push(format!(
                "paper {z} is also listed by title block `{other}`; of the two, the one named first is drawn on sheets that name none"
            ));
        }
    }
    let mut out = json!({"name": name, "title_block": t});
    prune_images(m);
    if !undefined.is_empty() {
        out["undefined"] = json!(undefined);
    }
    if !left_out.is_empty() {
        out["left_out"] = json!(left_out);
    }
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    Ok(out)
}

pub(super) fn place(s: &mut Session, p: &Value) -> R {
    let c = "place";
    let detail_number = p
        .get("detail_number")
        .map(|v| v.as_u64().filter(|n| *n > 0).ok_or_else(|| bad(c, "`detail_number` must be a positive integer")))
        .transpose()?;
    let m = &s.model;
    let sheet = match p.get("sheet") {
        Some(Value::String(n)) => m.sheet_numbered(n).ok_or_else(|| bad(c, format!("no sheet numbered `{n}`")))?,
        Some(v) => v.as_u64().filter(|id| m.sheet(*id).is_some()).ok_or_else(|| bad(c, format!("`sheet`: {v} is not a sheet")))?,
        None => return Err(bad(c, "`sheet`, a sheet's number or id, is required")),
    };
    let scale = num(c, p, "scale")?;
    let angle = angle_param(c, p, "angle")?.map_or(0.0, crate::model::normalize_angle);
    let at = point_opt(c, p, "at")?;
    let view = match p.get("view") {
        Some(Value::String(n)) => match m.view_named(n) {
            Some(id) => id,
            // A schedule, or the 3D view, comes to be as it's first placed: a schedule by its name in
            // English or in the project's language, named in the latter.
            None => {
                let builtin = schedule::builtin(Some(n), None);
                match (builtin, builtin.and_then(|(_, name)| schedule::named(m, name))) {
                    (_, Some(id)) => id,
                    (Some((of, name)), None) => {
                        let name = m.language.word(name).to_string();
                        s.model_mut().insert(Element::Schedule(Schedule { name, of: of.to_string(), ..Schedule::default() }))
                    }
                    (None, _) if n == "{3D}" => s.model_mut().insert(Element::View3D(View3D {
                        name: n.clone(),
                        azimuth: num(c, p, "azimuth")?.unwrap_or(view3d::AZIMUTH),
                        elevation: num(c, p, "elevation")?.unwrap_or(view3d::ELEVATION),
                        ..View3D::default_view()
                    })),
                    (None, _) => return Err(bad(c, format!("no level, section, elevation, schedule or 3D view named `{n}`"))),
                }
            }
        },
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|id| m.view_name(*id).is_some())
            .ok_or_else(|| bad(c, format!("`view`: {v} is not a plan, a section, an elevation, a schedule or a 3D view")))?,
        None => return Err(bad(c, "`view`, a level's, section's, elevation's, schedule's or 3D view's name or id, is required")),
    };
    // The view's own scale, unless told another; an unscaled 3D view's, one that fits the paper.
    let own = scale.is_none();
    let scale = scale.unwrap_or_else(|| sheet::default_scale(&s.model, sheet, view, angle));
    let at = match at {
        Some(at) => at,
        None => sheet::automatic_center(&s.model, sheet, view, scale, angle, detail_number).map_err(|why| bad(c, why))?,
    };
    // Off the paper, by hand or for want of room on it, it goes there all the same, and the reply says so. A detail placed
    // at another scale than its own is drawn so, but its callout says the detail's scale: say that too.
    let own_detail = match s.model.elements.get(view) {
        Some(Element::DetailView(v)) if (v.scale - scale).abs() > 1e-9 => {
            Some(format!("the detail is 1 : {}, and its viewport is placed at 1 : {scale}", v.scale))
        }
        _ => None,
    };
    let warning = own_detail.or_else(|| sheet::off_paper(&s.model, sheet, view, scale, at, angle, detail_number));
    let (sheet, view) = (s.model.guid(sheet), s.model.guid(view));
    // Told another, it keeps that one: only a viewport at its view's scale follows the view.
    let id = s.model_mut().insert(Element::Viewport(Viewport { sheet, view, at, scale, angle, follow_scale: own, detail_number }));
    let mut out = json!({"id": id, "at": at, "scale": scale, "angle": angle});
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}

/// A pattern a material shows, as `v` names it: one drawn in code, or one of the project's fill patterns.
pub(super) fn material_pattern(c: &str, m: &Model, key: &str, v: &Value) -> Result<(Pattern, Option<String>), String> {
    if let Ok(pattern) = serde_json::from_value::<Pattern>(v.clone()) {
        return Ok((pattern, None));
    }
    if let Some(n) = v.as_str().map(str::trim).filter(|n| m.fill_patterns.contains_key(*n)) {
        return Ok((Pattern::None, Some(n.to_string())));
    }
    let names: Vec<String> = Pattern::ALL.iter().map(|p| json!(p).as_str().unwrap_or_default().to_string()).collect();
    Err(bad(c, format!("`{key}`: {v} isn't a pattern: one of {}, or a fill pattern of the project's", names.join(", "))))
}

/// The colour `v` names for `key`, or none for null.
pub(super) fn material_colour(c: &str, key: &str, v: &Value) -> Result<Option<[u8; 3]>, String> {
    if v.is_null() {
        return Ok(None);
    }
    colour(v).map(Some).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))
}

pub(super) fn material(s: &mut Session, p: &Value) -> R {
    let c = "material";
    only(
        c,
        p,
        &[
            "name",
            "color",
            "transparency",
            "density",
            "mass_per_m2",
            "cut",
            "cut_color",
            "cut_background",
            "cut_background_color",
            "surface",
            "surface_color",
            "surface_background",
            "surface_background_color",
            "cut_image",
            "surface_image",
            "texture",
            "parameters",
            "rename",
            "duplicate",
            "delete",
        ],
    )?;
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    let m = s.model_mut();
    if let Some(copy) = string(c, p, "duplicate")? {
        let copy = copy.trim().to_string();
        if copy.is_empty() {
            return Err(bad(c, "`duplicate` needs a name for the copy"));
        }
        let Some(mat) = m.materials.get(&name).cloned() else {
            return Err(bad(c, format!("the library has no `{name}` to duplicate")));
        };
        if m.materials.contains_key(&copy) {
            return Err(bad(c, format!("the library already has `{copy}`")));
        }
        m.materials.insert(copy.clone(), mat.clone());
        return Ok(json!({"name": copy, "material": mat}));
    }
    if flag(c, p, "delete")? {
        if !m.materials.contains_key(&name) {
            return Err(bad(c, format!("the library has no `{name}`")));
        }
        if let Some((cat, n, ..)) = m.layered_types().find(|(.., l)| l.iter().any(|l| l.material == name)) {
            return Err(bad(c, format!("`{name}` is in {cat} type `{n}`'s layers; take it out of them first")));
        }
        if let Some(user) = m.material_user(&name) {
            return Err(bad(c, format!("`{name}` is in {user}; take it out of it first")));
        }
        m.materials.remove(&name);
        prune_images(m);
        return Ok(json!({"deleted": name}));
    }
    let mut mat = m.materials.get(&name).cloned().unwrap_or_default();
    match p.get("texture") {
        None => {}
        Some(Value::Null) => mat.texture = None,
        Some(Value::Object(o)) => mat.texture = Some(texture_param(c, m, o, mat.texture.take(), "texture")?),
        Some(v) => return Err(bad(c, format!("`texture` is {{kind, size?, angle?, offset?, path?}} or null, not {v}"))),
    }
    // A picture in place of the patterns: a texture of kind `image`, from a smaller file.
    for (key, slot) in [("cut_image", &mut mat.cut_image), ("surface_image", &mut mat.surface_image)] {
        match p.get(key) {
            None => {}
            Some(Value::Null) => *slot = None,
            Some(Value::Object(o)) => {
                if let Some(k) = o.keys().find(|k| !["size", "angle", "offset", "path", "image"].contains(&k.as_str())) {
                    return Err(bad(c, format!("`{key}`: `{k}` isn't one of size, angle, offset, path, image")));
                }
                let mut o = o.clone();
                o.insert("kind".into(), json!("image"));
                *slot = Some(texture_param(c, m, &o, slot.take(), key)?);
            }
            Some(v) => return Err(bad(c, format!("`{key}` is {{size?, angle?, offset?, path?, image?}} or null, not {v}"))),
        }
    }
    if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
        mat.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
    }
    if let Some(v) = p.get("transparency").filter(|v| !v.is_null()) {
        mat.transparency = v
            .as_u64()
            .filter(|t| *t <= 100)
            .and_then(|t| u8::try_from(t).ok())
            .ok_or_else(|| bad(c, format!("`transparency` is a whole percent, 0 to 100, not {v}")))?;
    }
    // What a material takeoff weighs it by, kg/m³ and, for a sheet, kg/m²: null or 0, not known.
    for (key, slot, max) in
        [("density", &mut mat.density, crate::takeoff::MAX_DENSITY), ("mass_per_m2", &mut mat.mass_per_m2, crate::takeoff::MAX_MASS_PER_M2)]
    {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            *slot = v
                .as_f64()
                .filter(|x| x.is_finite() && (0.0..=max).contains(x))
                .ok_or_else(|| bad(c, format!("`{key}` is a number from 0 to {max}, not {v}")))?;
        }
    }
    // A pattern drawn in code by its name, or one of the project's fill patterns.
    for (key, slot, fill) in [("cut", &mut mat.cut, &mut mat.cut_pattern), ("surface", &mut mat.surface, &mut mat.surface_pattern)] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            (*slot, *fill) = material_pattern(c, m, key, v)?;
        }
    }
    for (key, slot) in [("cut_color", &mut mat.cut_color), ("surface_color", &mut mat.surface_color)] {
        if let Some(v) = p.get(key) {
            *slot = material_colour(c, key, v)?;
        }
    }
    // What shows behind the foreground: `none` or null takes it away, and its colour may come before its pattern.
    for (key, tint, slot) in [
        ("cut_background", "cut_background_color", &mut mat.cut_background),
        ("surface_background", "surface_background_color", &mut mat.surface_background),
    ] {
        if let Some(v) = p.get(key) {
            let (pattern, fill) = if v.is_null() { (Pattern::None, None) } else { material_pattern(c, m, key, v)? };
            *slot = (pattern != Pattern::None || fill.is_some()).then(|| PatternLayer {
                pattern,
                fill,
                color: slot.as_ref().and_then(|l| l.color),
            });
        }
        if let Some(v) = p.get(tint) {
            let color = material_colour(c, tint, v)?;
            match slot {
                Some(layer) => layer.color = color,
                None if color.is_some() => *slot = Some(PatternLayer { color, ..PatternLayer::default() }),
                None => {}
            }
        }
    }
    match p.get("parameters") {
        None | Some(Value::Null) => {}
        Some(Value::Object(values)) => crate::materials::set_values(m, &mut mat, values).map_err(|e| bad(c, e))?,
        Some(v) => return Err(bad(c, format!("`parameters` is {{name: value}}, not {v}"))),
    }
    let name = match string(c, p, "rename")? {
        Some(to) => {
            let to = to.trim().to_string();
            if to.is_empty() {
                return Err(bad(c, "`rename` needs a name"));
            }
            if to != name && m.materials.contains_key(&to) {
                return Err(bad(c, format!("the library already has `{to}`")));
            }
            m.materials.remove(&name);
            m.library.renamed(&LibKind::Material, &name, &to);
            m.layers_mut().filter(|l| l.material == name).for_each(|l| l.material.clone_from(&to));
            m.rename_material_in_families(&name, &to);
            to
        }
        None => name,
    };
    m.materials.insert(name.clone(), mat.clone());
    prune_images(m);
    Ok(json!({"name": name, "material": mat}))
}

/// The pictures no material's texture or image fill and no title block's logo is made of, taken out of the project.
pub(super) fn prune_images(m: &mut Model) {
    let mut used: BTreeSet<String> = m.materials.values().flat_map(crate::model::Material::pictures).map(|t| t.image.clone()).collect();
    used.extend(m.title_blocks.values().flat_map(|t| t.logos.iter().map(|l| l.image.clone())));
    m.images.retain(|id, _| used.contains(id));
}

/// A title block's `logos` as `title_block` takes them: `[{path | image, at, width?, height?}, …]`, null for none. A `path`
/// is a PNG or a JPEG file, read into the project's pictures; an `image` is one the project holds. `at` is its bottom left
/// corner and `width` and `height` its size in mm, from the title block's bottom left corner; one of them alone keeps the
/// picture's proportions.
pub(super) fn logos_param(c: &str, m: &mut Model, v: &Value) -> Result<Vec<crate::titleblock::Logo>, String> {
    use crate::titleblock::{Logo, MAX_LOGOS};
    let list = match v {
        Value::Null => return Ok(Vec::new()),
        Value::Array(a) => a,
        _ => return Err(bad(c, format!("`logos` is [{{path or image, at, width?, height?}}, …], not {v}"))),
    };
    if list.len() > MAX_LOGOS {
        return Err(bad(c, format!("a title block holds up to {MAX_LOGOS} logos, not {}", list.len())));
    }
    let mut out = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let o = e.as_object().ok_or_else(|| bad(c, format!("logo {i} is {{path or image, at, width?, height?}}, not {e}")))?;
        if let Some(k) = o.keys().find(|k| !["path", "image", "at", "width", "height"].contains(&k.as_str())) {
            return Err(bad(c, format!("logo {i}: `{k}` isn't one of path, image, at, width, height")));
        }
        let (path, image) = (o.get("path").filter(|v| !v.is_null()), o.get("image").filter(|v| !v.is_null()));
        let (id, (pw, ph)) = match (path, image) {
            (Some(_), Some(_)) => {
                return Err(bad(
                    c,
                    format!("logo {i} names its picture by `path` (a file) or by `image` (one the project holds): give one"),
                ));
            }
            (None, None) => return Err(bad(c, format!("logo {i} needs its file, `path`, or a picture of the project's, `image`"))),
            (Some(path), None) => {
                let path = PathBuf::from(path.as_str().ok_or_else(|| bad(c, format!("logo {i}: `path` is a file's path, not {path}")))?);
                let len = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
                if len > texture::MAX_BYTES as u64 {
                    return Err(bad(c, format!("{} is too large ({len} bytes)", path.display())));
                }
                let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
                let stem = path.file_stem().map_or_else(|| "logo".into(), |s| s.to_string_lossy().into_owned());
                let picture = Picture::import(&stem, &bytes).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
                let (id, size) = (picture.id(), picture.size());
                if !m.images.contains_key(&id) && m.images.len() >= texture::MAX_IMAGES {
                    return Err(bad(
                        c,
                        format!("the project holds {} pictures already; take a texture or a logo away first", m.images.len()),
                    ));
                }
                m.images.insert(id.clone(), picture);
                (id, size)
            }
            (None, Some(image)) => {
                let id = image.as_str().ok_or_else(|| bad(c, format!("logo {i}: `image` is a picture's id, not {image}")))?.to_string();
                let size =
                    m.images.get(&id).map(Picture::size).ok_or_else(|| bad(c, format!("logo {i}: the project holds no picture `{id}`")))?;
                (id, size)
            }
        };
        let at = point_opt(c, e, "at")?
            .ok_or_else(|| bad(c, format!("logo {i} needs `at`: [x, y] mm from the title block's bottom left corner")))?;
        let aspect = ph as f64 / pw.max(1) as f64;
        let (width, height) = match (num(c, e, "width")?, num(c, e, "height")?) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * aspect),
            (None, Some(h)) => (h / aspect.max(f64::MIN_POSITIVE), h),
            (None, None) => return Err(bad(c, format!("logo {i} needs a `width` or a `height`, mm"))),
        };
        out.push(Logo { image: id, at, width, height });
    }
    Ok(out)
}

/// Two numbers, `[a, b]`, or one for both.
pub(super) fn pair(c: &str, key: &str, v: &Value) -> Result<[f64; 2], String> {
    let n = |x: &Value| {
        x.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad(c, format!("texture `{key}` is [a, b] numbers, or one, not {v}")))
    };
    match v {
        Value::Array(a) if a.len() == 2 => Ok([n(&a[0])?, n(&a[1])?]),
        v => n(v).map(|x| [x, x]),
    }
}

/// A material's texture as the JSON `p` says over its `old` one: kind, size, angle, offset, and for a picture the file to take
/// into the project (`path`) or the project's own picture (`image`). `what` is `texture`, or the image fill it is
/// (`cut_image`, `surface_image`), whose picture comes from a smaller file and is kept smaller.
pub(super) fn texture_param(c: &str, m: &mut Model, p: &Map<String, Value>, old: Option<Texture>, what: &str) -> Result<Texture, String> {
    if let Some(k) = p.keys().find(|k| !["kind", "size", "angle", "offset", "path", "image"].contains(&k.as_str())) {
        return Err(bad(c, format!("texture: `{k}` isn't one of kind, size, angle, offset, path, image")));
    }
    let fill = what != "texture";
    let (max_bytes, side) = if fill { (texture::FILL_MAX_BYTES, texture::FILL_MAX_SIDE) } else { (texture::MAX_BYTES, texture::MAX_SIDE) };
    let kinds: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
    let kind = match p.get("kind").filter(|v| !v.is_null()) {
        Some(v) => serde_json::from_value::<Kind>(v.clone())
            .map_err(|_| bad(c, format!("texture `kind`: {v} isn't one of {}", kinds.join(", "))))?,
        None => old.as_ref().map(|t| t.kind).ok_or_else(|| bad(c, format!("a texture needs a `kind`: one of {}", kinds.join(", "))))?,
    };
    // Over the old one while it's of this kind; else a new one at its natural size.
    let mut t = old.filter(|t| t.kind == kind).unwrap_or_else(|| Texture::new(kind));
    if let Some(v) = p.get("size").filter(|v| !v.is_null()) {
        t.size = pair(c, "size", v)?;
    }
    if let Some(v) = p.get("offset").filter(|v| !v.is_null()) {
        t.offset = pair(c, "offset", v)?;
    }
    if let Some(v) = p.get("angle").filter(|v| !v.is_null()) {
        t.angle = v.as_f64().ok_or_else(|| bad(c, format!("texture `angle` is a number of degrees, not {v}")))?;
    }
    match (kind, p.get("path").filter(|v| !v.is_null()), p.get("image").filter(|v| !v.is_null())) {
        (Kind::Image, Some(path), _) => {
            let path = PathBuf::from(path.as_str().ok_or_else(|| bad(c, format!("texture `path` is a file's path, not {path}")))?);
            let len = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
            if len > max_bytes as u64 {
                return Err(bad(
                    c,
                    format!("{} is too large ({len} bytes); {what} takes a file of up to {} MB", path.display(), max_bytes >> 20),
                ));
            }
            let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let stem = path.file_stem().map_or_else(|| "picture".into(), |s| s.to_string_lossy().into_owned());
            let picture = Picture::import_within(&stem, &bytes, side).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let (id, (w, h)) = (picture.id(), picture.size());
            if !m.images.contains_key(&id) && m.images.len() >= texture::MAX_IMAGES {
                return Err(bad(
                    c,
                    format!("the project holds {} pictures already; take a texture or an image fill of one away first", m.images.len()),
                ));
            }
            m.images.insert(id.clone(), picture);
            t.image = id;
            // A new picture covers a tile a metre across, as tall as its proportions make it.
            if p.get("size").is_none_or(Value::is_null) {
                t.size = [1000.0, 1000.0 * h as f64 / w.max(1) as f64];
            }
        }
        (Kind::Image, None, Some(image)) => {
            t.image = image.as_str().ok_or_else(|| bad(c, format!("texture `image` is a picture's id, not {image}")))?.to_string();
        }
        (Kind::Image, None, None) if t.image.is_empty() => {
            return Err(bad(c, "a texture of a picture needs its file, `path`, or one of the project's, `image`"));
        }
        (Kind::Image, None, None) => {}
        (_, None, None) => t.image.clear(),
        _ => return Err(bad(c, "only a texture of kind `image` takes a `path` or an `image`")),
    }
    t.check(&m.images).map_err(|e| bad(c, format!("{what}: {e}")))?;
    Ok(t)
}
