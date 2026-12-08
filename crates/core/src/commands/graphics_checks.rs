#[allow(unused_imports)]
use super::*;

pub(super) fn view_phase_filter(s: &mut Session, p: &Value) -> R {
    let c = "phase_filter";
    let name = name_opt(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required"))?;
    let m = &s.model;
    if flag(c, p, "delete")? {
        if !m.phase_filters.contains_key(&name) {
            return Err(bad(c, format!("there's no phase filter `{name}`")));
        }
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| graphics::graphics_of_element(e).is_some_and(|g| g.phase_filter.as_ref() == Some(&name)))
        {
            return Err(bad(c, format!("`{name}` is the phase filter of {}; give it another first", view_title(m, *id))));
        }
        if let Some(t) = m.view_templates.iter().find(|(_, t)| t.graphics.phase_filter.as_ref() == Some(&name)) {
            return Err(bad(c, format!("`{name}` is the phase filter of view template `{}`; give it another first", t.0)));
        }
        s.model_mut().phase_filters.remove(&name);
        return Ok(json!({"name": name, "deleted": true}));
    }
    let mut f = m.phase_filters.get(&name).cloned().unwrap_or_default();
    for status in phasing::Status::ALL {
        match p.get(status.name()) {
            v if absent(v) => {}
            Some(v) => {
                let how = serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, format!("`{}` is by-category, overridden or not-displayed, not {v}", status.name())))?;
                f.set(status, how);
            }
            None => {}
        }
    }
    if m.phase_filters.get(&name) != Some(&f) {
        s.model_mut().phase_filters.insert(name.clone(), f.clone());
    }
    Ok(json!({"name": name, "filter": f}))
}

pub(super) fn design_options(s: &mut Session, p: &Value) -> R {
    let c = "option";
    let set = name_opt(c, p, "set")?;
    let now = match p.get("now") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(n)) => Some(Some(n.clone())),
        Some(v) => return Err(bad(c, format!("`now` is `set: option`, or null, not {v}"))),
    };
    let Some(set) = set else {
        let Some(now) = now else { return Err(bad(c, "`set` is required: the design option set to make, change, rename or delete")) };
        if let Some(n) = &now
            && !phasing::option_exists(&s.model, n)
        {
            return Err(bad(c, format!("`now` is `set: option`, one the project has; `{n}` isn't")));
        }
        s.option = now;
        return Ok(json!({"now": s.option}));
    };
    let m = &s.model;
    let mine = |key: &str| name_opt(c, p, key);
    let (option, rename) = (mine("option")?, mine("rename")?);
    let (primary, delete, accept) = (mine("primary")?, flag(c, p, "delete")?, flag(c, p, "accept")?);
    let options: Option<Vec<String>> = match p.get("options") {
        v if absent(v) => None,
        Some(Value::Array(a)) if a.len() <= phasing::MAX_OPTIONS => {
            Some(a.iter().map(|v| name_of(c, v, "an option")).collect::<Result<_, _>>()?)
        }
        Some(v) => return Err(bad(c, format!("`options` is a list of up to {} names, not {v}", phasing::MAX_OPTIONS))),
        None => None,
    };
    let exists = m.option_sets.get(&set).cloned();
    if set.contains(':') {
        return Err(bad(c, format!("set `{set}`: a name has no colon in it")));
    }
    if let Some(list) = &options {
        if list.is_empty() {
            return Err(bad(c, format!("set `{set}`: `options` names at least one option, not none")));
        }
        for (i, o) in list.iter().enumerate() {
            if o.contains(':') {
                return Err(bad(c, format!("set `{set}`: option `{o}`: a name has no colon in it")));
            }
            if list[..i].contains(o) {
                return Err(bad(c, format!("set `{set}` has option `{o}` twice")));
            }
        }
    }
    // Delete and accept: what is in the set goes, or the primary's stays.
    if delete || accept {
        let existing = exists.ok_or_else(|| {
            bad(c, format!("no design option set `{set}`{}", known_names(&m.option_sets.keys().map(String::as_str).collect::<Vec<_>>())))
        })?;
        let keep = accept.then(|| existing.primary.clone());
        let mut gone = Vec::new();
        let mut kept = Vec::new();
        for o in &existing.options {
            let held = phasing::holders(m, phasing::OPTION, &format!("{set}: {o}"));
            if keep.as_ref() == Some(o) { kept.extend(held) } else { gone.extend(held) }
        }
        let deleted = if gone.is_empty() { json!([]) } else { delete_elements(s, &gone)? };
        let m = s.model_mut();
        for id in kept {
            if let Some(params) = m.elements.get_mut(id).and_then(Element::params_mut) {
                params.remove(phasing::OPTION);
            }
        }
        m.option_sets.remove(&set);
        phasing::forget_set(m, &set);
        if s.option.as_deref().is_some_and(|o| o.starts_with(&format!("{set}: "))) {
            s.option = None;
        }
        return Ok(json!({"set": set, "deleted": deleted}));
    }
    // Rename the set, or one of its options.
    if let Some(to) = rename {
        let existing = exists.ok_or_else(|| bad(c, format!("no design option set `{set}`")))?;
        if to.contains(':') {
            return Err(bad(c, format!("`{to}`: a name has no colon in it")));
        }
        match option {
            Some(o) => {
                if !existing.options.contains(&o) {
                    return Err(bad(c, format!("set `{set}` has no option `{o}` (there are: {})", existing.options.join(", "))));
                }
                if to != o && existing.options.contains(&to) {
                    return Err(bad(c, format!("set `{set}` has an option `{to}` already")));
                }
                let m = s.model_mut();
                phasing::rename_option(m, &set, &o, &to);
                if s.option.as_deref() == Some(&format!("{set}: {o}")) {
                    s.option = Some(format!("{set}: {to}"));
                }
            }
            None => {
                if to != set && s.model.option_sets.contains_key(&to) {
                    return Err(bad(c, format!("there's a design option set `{to}` already")));
                }
                phasing::rename_set(s.model_mut(), &set, &to);
                if let Some(rest) = s.option.as_deref().and_then(|o| o.strip_prefix(&format!("{set}: "))) {
                    s.option = Some(format!("{to}: {rest}"));
                }
                let m = &s.model;
                let set = m.option_sets.get(&to).cloned();
                if let Some(now) = now {
                    if let Some(n) = &now
                        && !phasing::option_exists(m, n)
                    {
                        return Err(bad(c, format!("`now` is `set: option`, one the project has; `{n}` isn't")));
                    }
                    s.option = now;
                }
                return Ok(json!({"set": to, "options": set.as_ref().map(|x| &x.options), "primary": set.map(|x| x.primary)}));
            }
        }
    } else if options.is_some() || primary.is_some() || exists.is_none() {
        // Make the set, or change its options and its primary.
        let new_options = match (&options, &exists) {
            (Some(list), _) => list.clone(),
            (None, Some(e)) => e.options.clone(),
            (None, None) => {
                return Err(bad(
                    c,
                    format!("design option set `{set}` doesn't exist: make it with `options`, [\"Option 1\", \"Option 2\"]"),
                ));
            }
        };
        let new_primary = primary
            .or_else(|| exists.as_ref().map(|e| e.primary.clone()).filter(|x| new_options.contains(x)))
            .unwrap_or_else(|| new_options.first().cloned().unwrap_or_default());
        let made = phasing::OptionSet { options: new_options, primary: new_primary };
        // An option with elements in it can't go.
        if let Some(old) = &exists
            && let Some(o) = old
                .options
                .iter()
                .find(|o| !made.options.contains(o) && !phasing::holders(&s.model, phasing::OPTION, &format!("{set}: {o}")).is_empty())
        {
            return Err(bad(
                c,
                format!("option `{o}` has elements in it; move them (modify {{params}}) or `accept`/`delete` the set first"),
            ));
        }
        let m = s.model_mut();
        if let Some(old) = &exists {
            for o in old.options.iter().filter(|o| !made.options.contains(o)) {
                phasing::forget_option(m, &set, o);
            }
        }
        m.option_sets.insert(set.clone(), made);
    }
    if let Some(now) = now {
        if let Some(n) = &now
            && !phasing::option_exists(&s.model, n)
        {
            return Err(bad(c, format!("`now` is `set: option`, one the project has; `{n}` isn't")));
        }
        s.option = now;
    }
    let made = s.model.option_sets.get(&set).cloned();
    Ok(json!({"set": set, "options": made.as_ref().map(|x| &x.options), "primary": made.map(|x| x.primary), "now": s.option}))
}

/// Delete elements `ids` as the `delete` command does: what hangs on them goes too. The reply's ids.
pub(crate) fn delete_elements(s: &mut Session, ids: &[Id]) -> Result<Value, String> {
    delete(s, &json!({"ids": ids})).map(|r| r["deleted"].clone())
}

pub(super) fn measure(_: &mut Session, p: &Value) -> R {
    let c = "measure";
    let r = snap::ruler(point_req(c, p, "from")?, point_req(c, p, "to")?);
    let to = |x: f64, k: f64| (x * k).round() / k + 0.0;
    Ok(json!({"length": to(r.length, 100.0), "dx": to(r.dx, 100.0), "dy": to(r.dy, 100.0), "angle": to(r.angle, 1e4)}))
}

/// A number of `key` within `lo..=hi`, or `default` when absent.
pub(super) fn within(c: &str, p: &Value, key: &str, default: f64, lo: f64, hi: f64) -> Result<f64, String> {
    match p.get(key) {
        v if absent(v) => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && *x >= lo && *x <= hi)
            .ok_or_else(|| bad(c, format!("`{key}` must be a number from {lo} to {hi}, got {v}"))),
        None => Ok(default),
    }
}

/// A choice among `names`, as text; `default` when absent.
/// A set of rules an electrical command follows: the project's (its code, amendments and changes), or one of BIMCraft's library.
pub(super) enum Held<T: 'static> {
    Project(Box<T>),
    Library(&'static T),
}

impl<T> std::ops::Deref for Held<T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Held::Project(t) => t,
            Held::Library(t) => t,
        }
    }
}

/// The rules of electrical section `key` a command follows: the project's where `param` names none or names the project's own
/// (`name` says a set's name), else BIMCraft's of that name, from `all`. `own_only` takes the project's only where one of its
/// codes or changes holds the section, not the library's (a utility's method, which no project follows by default).
pub(super) fn held<T: serde::de::DeserializeOwned>(
    s: &Session,
    c: &str,
    p: &Value,
    (key, param): (&str, &str),
    all: &'static [T],
    name: fn(&T) -> &str,
    own_only: bool,
) -> Result<Option<Held<T>>, String> {
    let project = s.model.section_as::<T>(crate::codes::Discipline::Electrical, key).filter(|(_, own)| *own || !own_only);
    match p.get(param) {
        v if absent(v) => Ok(match project {
            Some((t, _)) => Some(Held::Project(Box::new(t))),
            None if own_only => None,
            None => all.first().map(Held::Library),
        }),
        Some(Value::String(n)) => {
            if let Some((t, _)) = project.filter(|(t, _)| name(t) == n) {
                return Ok(Some(Held::Project(Box::new(t))));
            }
            let names: Vec<&str> = all.iter().map(name).collect();
            all.iter()
                .find(|t| name(t) == n)
                .map(|t| Some(Held::Library(t)))
                .ok_or_else(|| bad(c, format!("`{param}` must be one of {}, got \"{n}\"", names.join(", "))))
        }
        Some(v) => Err(bad(c, format!("`{param}` is a name, not {v}"))),
        None => Ok(None),
    }
}

/// The rules of electrical section `key` a command follows: the project's, else BIMCraft's.
pub(super) fn rules_of<T: serde::de::DeserializeOwned>(s: &Session, c: &str, key: &str, all: &'static [T]) -> Result<Held<T>, String> {
    held(s, c, &Value::Null, (key, ""), all, |_| "", false)?
        .ok_or_else(|| bad(c, format!("the building codes have no `{key}` section (Manage > Building Codes > Electrical)")))
}

pub(super) fn choice<'a>(c: &str, p: &'a Value, key: &str, names: &[&str], default: &'a str) -> Result<&'a str, String> {
    match p.get(key) {
        v if absent(v) => Ok(default),
        Some(Value::String(t)) if names.contains(&t.as_str()) => Ok(t.as_str()),
        Some(v) => Err(bad(c, format!("`{key}` must be one of {}, got {v}", names.join(", ")))),
        None => Ok(default),
    }
}

/// The keys of `circuit` as the sizing of NBR 5410 takes them.
pub(super) const SIZING_KEYS: &[&str] = &[
    "load",
    "apparent",
    "demand",
    "power_factor",
    "phases",
    "system",
    "use",
    "length",
    "method",
    "insulation",
    "conductor",
    "ambient",
    "grouped",
    "bundle",
    "spacing",
    "soil",
    "section",
    "breaker",
    "drop_limit",
    "reduced_neutral",
];

/// The keys of `circuit` as a circuit of the model takes them.
pub(super) const CIRCUIT_KEYS: &[&str] = &[
    "devices",
    "panel",
    "id",
    "add",
    "remove",
    "name",
    "number",
    "rating",
    "poles",
    "voltage",
    "classification",
    "demand_factor",
    "wires",
    "delete",
    "list",
];

/// `circuit`: a circuit of the model when it is given any of that circuit's keys, the NBR 5410 sizing otherwise (and when it is
/// given none, which is what it always did); the keys of both are refused.
pub(super) fn circuit(s: &mut Session, p: &Value) -> R {
    let c = "circuit";
    let found = |list: &[&str]| -> Vec<String> {
        p.as_object().map(|o| o.keys().filter(|k| list.contains(&k.as_str())).map(|k| format!("`{k}`")).collect()).unwrap_or_default()
    };
    let (own, sizing) = (found(CIRCUIT_KEYS), found(SIZING_KEYS));
    match (own.is_empty(), sizing.is_empty()) {
        (false, false) => Err(bad(
            c,
            format!(
                "{} belong to a circuit of the model (devices, panel…) and {} to the sizing of one (load, section…): give one or the other",
                own.join(", "),
                sizing.join(", ")
            ),
        )),
        (false, true) => circuit_of_model(s, p),
        _ => circuit_size(s, p),
    }
}

/// The elements `key` of `p` lists, each by id or GUID, if it is given.
pub(super) fn element_list(c: &str, m: &Model, p: &Value, key: &str) -> Result<Option<Vec<Id>>, String> {
    use crate::electrical::MAX_DEVICES;
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Array(a)) if a.len() <= MAX_DEVICES => a.iter().map(|v| element_id(c, m, v)).collect::<Result<_, _>>().map(Some),
        Some(Value::Array(_)) => Err(bad(c, format!("`{key}` lists more than {MAX_DEVICES} elements"))),
        Some(v) => Err(bad(c, format!("`{key}` must be a list of element ids, got {v}"))),
        None => Ok(None),
    }
}

/// A circuit of the model: made, changed, its devices added or taken out, taken away, or listed.
pub(super) fn circuit_of_model(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{self, Circuit, Wires};
    let c = "circuit";
    only(c, p, CIRCUIT_KEYS)?;
    let m = &s.model;
    let given = |k: &str| p.get(k).is_some_and(|v| !v.is_null());
    let id = match p.get("id") {
        v if absent(v) => None,
        Some(v) => Some(element_id(c, m, v)?),
        None => None,
    };
    if let Some(id) = id
        && !matches!(m.elements.get(id), Some(Element::Circuit(_)))
    {
        return Err(bad(c, format!("element {id} is not a circuit")));
    }
    let panel = match p.get("panel") {
        v if absent(v) => None,
        Some(v) => {
            let pid = element_id(c, m, v)?;
            electrical::board(m, pid).ok_or_else(|| bad(c, format!("element {pid} is not a distribution board")))?;
            Some(pid)
        }
        None => None,
    };
    // Listing: every circuit, or those of one board.
    if flag(c, p, "list")? || (id.is_none() && panel.is_some() && CIRCUIT_KEYS.iter().filter(|k| given(k)).all(|k| *k == "panel")) {
        let guid = panel.map(|b| m.guid(b));
        let all: Vec<Value> = m
            .elements
            .iter()
            .filter(|(_, e)| matches!(e, Element::Circuit(x) if guid.is_none_or(|g| x.panel == g)))
            .map(|(i, _)| element_json(m, *i))
            .collect();
        return Ok(json!({"circuits": all}));
    }
    if flag(c, p, "delete")? {
        let id = id.ok_or_else(|| bad(c, "`id` is required: the circuit to delete"))?;
        s.model_mut().elements.remove(id);
        return Ok(json!({"deleted": id}));
    }
    // What it is asked to be.
    let name = string(c, p, "name")?;
    let classification = string(c, p, "classification")?;
    let rating = amount(c, p, "rating", "amperes")?;
    let demand = amount(c, p, "demand_factor", "a share of its load")?;
    let poles = small(c, p, "poles")?;
    let number = match p.get("number") {
        v if absent(v) => None,
        Some(v) => Some(
            v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(c, format!("`number` must be a whole number, got {v}")))?,
        ),
        None => None,
    };
    let voltage = clearable(c, p, "voltage")?;
    let wires: Option<Option<Wires>> =
        match p.get("wires") {
            v if absent(v) => None,
            Some(Value::String(t)) if t.trim().is_empty() => Some(None),
            Some(v) => Some(Some(serde_json::from_value(v.clone()).map_err(|e| {
                bad(c, format!("`wires` must be {{hot: {{wire_type, section}}, neutral?, ground?}} (sections in mm²): {e}"))
            })?)),
            None => None,
        };
    let (devices, add, remove) = (element_list(c, m, p, "devices")?, element_list(c, m, p, "add")?, element_list(c, m, p, "remove")?);
    // Changed.
    if let Some(id) = id {
        let Some(Element::Circuit(old)) = m.elements.get(id) else { return Err(bad(c, format!("element {id} is not a circuit"))) };
        let mut x: Circuit = old.clone();
        if let Some(b) = panel {
            x.panel = m.guid(b);
        }
        if let Some(list) = &devices {
            x.devices = list.iter().map(|i| m.guid(*i)).collect();
        }
        for r in remove.iter().flatten() {
            let g = m.guid(*r);
            let before = x.devices.len();
            x.devices.retain(|d| *d != g);
            if x.devices.len() == before {
                return Err(bad(c, format!("device {r} isn't in circuit {id}")));
            }
        }
        x.devices.extend(add.iter().flatten().map(|i| m.guid(*i)));
        if let Some(n) = name {
            x.name = n;
        }
        if let Some(k) = classification {
            x.classification = k;
        }
        if let Some(a) = rating {
            x.rating_a = a;
        }
        if let Some(d) = demand {
            x.demand_factor = d;
        }
        if let Some(n) = poles {
            x.poles = n;
        }
        if let Some(n) = number {
            x.number = n;
        }
        if let Some(v) = voltage {
            x.voltage = v;
        }
        if let Some(w) = wires {
            x.wires = w;
        }
        s.model_mut().elements.insert(id, Element::Circuit(x));
        return Ok(json!({"id": id, "circuit": element_json(&s.model, id)}));
    }
    // Made.
    let Some(pid) = panel else { return Err(bad(c, "`panel` is required: the distribution board the circuit is on")) };
    let devices = devices.ok_or_else(|| bad(c, "`devices` [id, …] is required: what the circuit holds (an empty list makes a spare)"))?;
    if add.is_some() || remove.is_some() {
        return Err(bad(c, "`add` and `remove` change a circuit that is there: give its `id`"));
    }
    let powers: Vec<crate::family::ConnectorValues> = devices.iter().filter_map(|i| electrical::device_power(m, *i).ok()).collect();
    let poles = poles.or_else(|| powers.first().map(|p| p.poles)).unwrap_or(1);
    let mut x = Circuit {
        panel: m.guid(pid),
        // The first slots it fits in; with none left, past the last, which `Model::check` refuses by saying the board is full.
        number: number.or_else(|| electrical::free_number(m, pid, poles, None, None)).unwrap_or_else(|| {
            electrical::occupied(m, pid).keys().next_back().map_or(1, |last| last.saturating_add(1)).min(electrical::MAX_NUMBER)
        }),
        name: name.unwrap_or_default(),
        rating_a: rating.unwrap_or(16.0),
        poles,
        voltage: voltage.flatten(),
        classification: classification
            .unwrap_or_else(|| powers.iter().map(|p| p.classification.clone()).find(|k| !k.is_empty()).unwrap_or_default()),
        demand_factor: demand.unwrap_or(1.0),
        devices: devices.iter().map(|i| m.guid(*i)).collect(),
        wires: wires.flatten(),
    };
    // A breaker for the load, the next standard one up, when none is asked for.
    if rating.is_none()
        && let Some(t) = electrical::circuit_totals(m, &x)
        && t.installed_va > 0.0
        && let Ok(r) = rules_of(s, "circuit", "circuits", crate::nbr5410::rule_sets())
    {
        let need = t.current_a.max(r.least_breaker);
        x.rating_a = r.breakers.iter().copied().find(|b| *b >= need).unwrap_or(x.rating_a);
    }
    let id = s.model_mut().insert(Element::Circuit(x));
    Ok(json!({"id": id, "circuit": element_json(&s.model, id)}))
}

pub(super) fn circuit_size(s: &mut Session, p: &Value) -> R {
    use crate::nbr5410::{self as e, Circuit, Insulation, Phases, Use};
    let c = "circuit";
    let r = rules_of(s, c, "circuits", e::rule_sets())?;
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = SIZING_KEYS;
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let load = within(c, p, "load", 0.0, 0.0, 1.0e9)?;
    if load <= 0.0 {
        return Err(bad(c, "`load` (W, or VA with `apparent`) is required"));
    }
    let systems: Vec<&str> = r.systems.iter().map(|s| s.name.as_str()).collect();
    let system = choice(c, p, "system", &systems, systems.first().copied().unwrap_or_default())?;
    let methods = r.method_keys();
    let sections_ok = |x: f64| r.sections.iter().any(|s| (s - x).abs() < 1e-9);
    let section = within(c, p, "section", 0.0, 0.0, 1000.0)?;
    if section > 0.0 && !sections_ok(section) {
        return Err(bad(
            c,
            format!("`section` must be one of the standard's: {}", r.sections.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", ")),
        ));
    }
    let breaker = within(c, p, "breaker", 0.0, 0.0, 1000.0)?;
    if breaker > 0.0 && !r.breakers.iter().any(|b| (b - breaker).abs() < 1e-9) {
        return Err(bad(
            c,
            format!("`breaker` must be one of: {}", r.breakers.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ")),
        ));
    }
    let ambient = match p.get("ambient") {
        v if absent(v) => None,
        _ => Some(within(c, p, "ambient", 30.0, -50.0, 200.0)?),
    };
    let circuit = Circuit {
        load,
        apparent: flag(c, p, "apparent")?,
        demand: within(c, p, "demand", 1.0, f64::MIN_POSITIVE, 1.0)?,
        power_factor: within(c, p, "power_factor", 1.0, f64::MIN_POSITIVE, 1.0)?,
        phases: Phases::parse(choice(c, p, "phases", &["FN", "FF", "3F", "3FN"], "FN")?).unwrap_or(Phases::PhaseNeutral),
        system: systems.iter().position(|s| *s == system).unwrap_or(0),
        use_: if choice(c, p, "use", &["power", "lighting"], "power")? == "lighting" { Use::Lighting } else { Use::Power },
        length: within(c, p, "length", 0.0, 0.0, MAX_COORD)? / 1000.0,
        method: choice(c, p, "method", &methods, &r.default_method)?.to_string(),
        insulation: Insulation::parse(choice(c, p, "insulation", &["pvc", "epr"], "pvc")?).unwrap_or(Insulation::Pvc),
        flexible: choice(c, p, "conductor", &["flexible", "rigid"], "flexible")? == "flexible",
        ambient,
        grouped: within(c, p, "grouped", 1.0, 1.0, 1000.0)?.round() as u32,
        bundle: flag(c, p, "bundle")?,
        spacing: within(c, p, "spacing", 0.0, 0.0, 100_000.0)? / 1000.0,
        soil: within(c, p, "soil", r.reference_soil_resistivity, 0.0, 100.0)?,
        section,
        breaker,
        drop_limit: within(c, p, "drop_limit", r.drop_limit, f64::MIN_POSITIVE, 100.0)?,
        reduced_neutral: flag(c, p, "reduced_neutral")?,
    };
    let d = e::design(&r, &circuit);
    if let Some(fault) = d.fault {
        return Err(bad(c, fault.message()));
    }
    let round = |x: f64, k: f64| (x * k).round() / k + 0.0;
    let evaluation = |v: &e::Evaluation| {
        json!({"section_mm2": v.section, "breaker_a": v.breaker, "carries_a": round(v.carries, 100.0), "carries_ok": v.ampacity_ok,
               "breaker_ok": v.breaker_ok, "drop_percent": v.drop.map(|d| round(d.0, 100.0)), "drop_ok": v.drop.map(|d| d.1),
               "minimum_section_ok": v.minimum_ok})
    };
    let Some(n) = d.needed else { return Err(bad(c, e::Fault::TooBig.message())) };
    Ok(json!({
        "current_a": round(d.current, 100.0),
        "volts": d.volts,
        "minimum_section_mm2": d.minimum,
        "factors": d.factors.map(|f| json!({"temperature": f.temperature, "grouping": f.grouping, "soil": f.soil})),
        "section_mm2": n.section,
        "breaker_a": n.breaker,
        "carries_a": round(n.carries, 100.0),
        "drop_percent": n.drop.map(|d| round(d.0, 100.0)),
        "conductors": e::cable_text(&r, circuit.phases, n.section, circuit.reduced_neutral),
        "grew": section < n.section - 1e-9 || breaker < n.breaker - 1e-9,
        "chosen": d.chosen.as_ref().map(evaluation),
    }))
}

pub(super) fn conduit_fill(s: &mut Session, p: &Value) -> R {
    use crate::conduit;
    use crate::nbr5410::Phases;
    let c = "conduit_fill";
    let r = rules_of(s, c, "conduit_fill", conduit::rule_sets())?;
    let sizing = rules_of(s, c, "circuits", crate::nbr5410::rule_sets())?;
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &["section", "phases", "circuits", "reduced_neutral", "family", "size"];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let section = within(c, p, "section", 0.0, 0.0, 1000.0)?;
    if section <= 0.0 {
        return Err(bad(c, "`section` (mm²) is required"));
    }
    let phases = Phases::parse(choice(c, p, "phases", &["FN", "FF", "3F", "3FN"], "FN")?).unwrap_or(Phases::PhaseNeutral);
    let circuits = within(c, p, "circuits", 1.0, 1.0, 1000.0)?.round() as usize;
    let keys: Vec<&str> = r.families.iter().map(|f| f.key.as_str()).collect();
    let family = r.family(choice(c, p, "family", &keys, &r.default_family)?).ok_or_else(|| bad(c, "no such family"))?;
    let one = conduit::conductors(&sizing, phases, section, flag(c, p, "reduced_neutral")?);
    let all: Vec<f64> = (0..circuits).flat_map(|_| one.iter().copied()).collect();
    let source = json!({"maker": family.maker, "document": family.document, "page": family.page, "url": family.url, "inside": "outside less twice the wall"});
    if let Some(s) = one.iter().find(|s| r.cable_diameter(**s).is_none()) {
        return Ok(
            json!({"conductors": all.len(), "pending": format!("the catalogue has no outside diameter for a cable of {s} mm²"), "source": source}),
        );
    }
    let round = |x: f64, k: f64| (x * k).round() / k + 0.0;
    let smallest = r.smallest(family, &all).map(|s| s.0.clone());
    let size = match string(c, p, "size")? {
        None => None,
        Some(mark) => Some(family.sizes.iter().find(|s| s.0 == mark).ok_or_else(|| {
            bad(c, format!("`size` must be one of {}", family.sizes.iter().map(|s| s.0.as_str()).collect::<Vec<_>>().join(", ")))
        })?),
    };
    let fill = size.and_then(|s| r.fill(s, &all));
    Ok(json!({
        "conductors": all.len(),
        "circuits": circuits,
        "sections_mm2": one,
        "smallest": smallest,
        "size": size.map(|s| s.0.as_str()),
        "inside_mm": size.map(|s| round(conduit::inside(s), 100.0)),
        "fill_percent": fill.map(|f| round(f.ratio * 100.0, 10.0)),
        "limit_percent": fill.map(|f| round(f.limit * 100.0, 10.0)),
        "ok": fill.map(|f| f.ok),
        "source": source,
    }))
}

pub(super) fn drain_size(s: &mut Session, p: &Value) -> R {
    use crate::drainage::Role;
    let c = "drain_size";
    // The project's rules: its plumbing code's Sanitary Drainage and Fixtures.
    let rules = s.model.rules::<crate::drainage::DrainageRules>();
    let library = s.model.rules::<crate::plumbing::Fixtures>();
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &["units", "fixtures", "role", "slope", "floors", "min_dn"];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let mut units = within(c, p, "units", 0.0, 0.0, 1.0e7)?;
    let mut minimum = within(c, p, "min_dn", 0.0, 0.0, 1000.0)?;
    let mut fixtures_dn = 0.0;
    match p.get("fixtures") {
        v if absent(v) => {}
        Some(Value::Object(f)) => {
            let mut sum = 0.0;
            for (kind, n) in f {
                let (u, dn) = library
                    .fixture(kind)
                    .map(|f| (f.uhc, f.drain_dn))
                    .ok_or_else(|| bad(c, format!("`fixtures`: no fixture `{kind}`, use {}", library.kinds().join(", "))))?;
                let n = n
                    .as_f64()
                    .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 10_000.0 && n.fract() == 0.0)
                    .ok_or_else(|| bad(c, format!("`fixtures`: `{kind}` must be a whole number from 0 to 10000, got {n}")))?;
                sum += u * n;
                if n > 0.0 {
                    fixtures_dn = f64::max(fixtures_dn, dn);
                }
            }
            units += sum;
        }
        Some(v) => return Err(bad(c, format!("`fixtures` must be an object {{kind: count}}, got {v}"))),
        None => {}
    }
    if units <= 0.0 {
        return Err(bad(c, "`units` (UHC) or `fixtures` is required"));
    }
    minimum = minimum.max(fixtures_dn);
    let role = Role::parse(choice(c, p, "role", &["branch", "main", "stack"], "branch")?).unwrap_or(Role::Branch);
    let slope = within(c, p, "slope", 0.01, 0.0, 1.0)?;
    let floors = within(c, p, "floors", 1.0, 1.0, 1000.0)?.round() as u32;
    let dn = rules.smallest(units, slope, role, floors, minimum)
        .ok_or_else(|| {
        let most = rules.dns.iter().map(|dn| (*dn, rules.capacity(*dn, slope, role, floors))).fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        bad(
            c,
            format!(
                "{units} UHC is more than the tables of this version list for this role and slope: the most is DN {} at {} UHC (a blank in the standard's table means not allowed, not that the tables ended); split the load, or give a steeper `slope`",
                most.0, most.1
            ),
        )
    })?;
    Ok(json!({"units": units, "dn": dn, "capacity": rules.capacity(dn, slope, role, floors), "minimum_dn": minimum}))
}

pub(super) fn vent_size(s: &mut Session, p: &Value) -> R {
    let c = "vent_size";
    let rules = s.model.rules::<crate::drainage::DrainageRules>();
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &["units", "wc", "stack_dn", "length", "trap_dn"];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let units = within(c, p, "units", 0.0, 0.0, 1.0e7)?;
    if units <= 0.0 {
        return Err(bad(c, "`units` (UHC of what it vents) is required"));
    }
    let dns = &rules.dns;
    let mut out = serde_json::Map::new();
    let dn = if absent(p.get("stack_dn")) {
        rules
            .branch_vent(units, flag(c, p, "wc")?)
            .ok_or_else(|| bad(c, format!("{units} UHC is more than the table gives a branch vent (Tabela 8)")))?
    } else {
        let served = within(c, p, "stack_dn", 0.0, 0.0, 1000.0)?;
        if !dns.iter().any(|d| (d - served).abs() < 1e-9) {
            return Err(bad(c, format!("`stack_dn` must be one of {}", dns.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", "))));
        }
        if absent(p.get("length")) {
            return Err(bad(c, "`length` (mm, from the foot to the open end) is required with `stack_dn`"));
        }
        let length = within(c, p, "length", 0.0, 0.0, MAX_COORD)? / 1000.0;
        let dn = rules
            .vent_stack(served, units, length)
            .ok_or_else(|| bad(c, "no vent of the table (Tabela 2) is long enough for that, or the units pass its last row"))?;
        out.insert("longest_m".into(), json!(rules.vent_stack_limit(served, units, dn)));
        dn
    };
    out.insert("dn".into(), json!(dn));
    if !absent(p.get("trap_dn")) {
        let t = within(c, p, "trap_dn", 0.0, 0.0, 1000.0)?;
        let mm = rules.trap_distance(t).ok_or_else(|| {
            let dns: Vec<String> = rules.trap_to_vent.iter().map(|r| r[0].to_string()).collect();
            bad(c, format!("`trap_dn` must be one of {} (the trap's table)", dns.join(", ")))
        })?;
        out.insert("trap_to_vent_mm".into(), json!(mm));
    }
    Ok(Value::Object(out))
}

/// The phases a unit asks, if any.
pub(super) fn unit_phases(c: &str, p: &Value) -> Result<Option<u8>, String> {
    match p.get("phases").filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => match v.as_u64() {
            Some(n @ 1..=3) => Ok(Some(n as u8)),
            _ => Err(bad(c, format!("`phases` is 1, 2 or 3, got {v}"))),
        },
    }
}

/// `demand` by annexes (Enel's GRI-0017): the standard leaves the demand to the designer, so it frames the supply by the installed
/// load in an annex for each network (one goes by the demand current), and carries the designer's demand if one is given.
pub(super) fn demand_by_annexes(p: &Value, utility: &str, source: &str, a: &crate::demand::ByAnnexes) -> R {
    let c = "demand";
    const KEYS: &[&str] = &["utility", "network", "installed_kw", "demand_current_a", "phases", "demand_kva"];
    if let Some(k) = p.as_object().and_then(|o| o.keys().find(|k| !KEYS.contains(&k.as_str()))) {
        return Err(bad(c, format!("`{k}` isn't one of {utility}'s parameters: {}", KEYS.join(", "))));
    }
    let networks = a.network_names();
    let name = choice(c, p, "network", &networks, "")?;
    if name.is_empty() {
        return Err(bad(c, format!("`network` is required: {}", networks.join(", "))));
    }
    let phases = unit_phases(c, p)?;
    let demand_kva = match p.get("demand_kva").filter(|v| !v.is_null()) {
        None => None,
        Some(_) => Some(within(c, p, "demand_kva", 0.0, 0.0, 1.0e6)?),
    };
    let by = &a.by_current;
    if name == by.network {
        // This annex goes by the current the designer's demand draws, not by the installed load.
        if p.get("installed_kw").is_some_and(|v| !v.is_null()) {
            return Err(bad(c, format!("Anexo {} (`{}`) goes by `demand_current_a`, not by `installed_kw`", by.annex, by.network)));
        }
        if absent(p.get("demand_current_a")) {
            return Err(bad(c, format!("`demand_current_a` (the designer's demand current, A) is required for `{}`", by.network)));
        }
        let amps = within(c, p, "demand_current_a", 0.0, 0.0, 1.0e6)?;
        let rows = a.by_current(amps, phases);
        let (category, note) = match rows.as_ref().and_then(|r| r.first()) {
            Some(r) => (
                json!({
                    "names": r.names,
                    "breaker_a": r.breaker,
                    "connection_mm2": r.connection,
                    "entry_mm2": r.entry,
                    "earthing_mm2": r.earthing,
                    "measurement": r.measurement,
                }),
                Value::Null,
            ),
            None => {
                let last = by.rows.iter().map(|r| r.breaker).fold(0.0, f64::max);
                (Value::Null, json!(format!("above the last breaker of Anexo {}: {last} A", by.annex)))
            }
        };
        let candidates: Vec<&str> = rows.iter().flatten().flat_map(|r| r.names.iter().map(String::as_str)).collect();
        return Ok(json!({
            "utility": utility,
            "source": source,
            "annex": by.annex,
            "network": name,
            "installed_kw": Value::Null,
            "demand_current_a": amps,
            "phases": phases,
            "category": category,
            "candidates": candidates,
            "category_note": note,
            "demand_kva": demand_kva,
            "demand_note": a.demand_note,
            "not_covered": a.not_covered,
        }));
    }
    let annex = a.annex(name).ok_or_else(|| bad(c, format!("`network` is one of {}", networks.join(", "))))?;
    if p.get("demand_current_a").is_some_and(|v| !v.is_null()) {
        return Err(bad(
            c,
            format!("`demand_current_a` is for `{}` (Anexo {}); the other networks go by `installed_kw`", by.network, by.annex),
        ));
    }
    if absent(p.get("installed_kw")) {
        return Err(bad(c, "`installed_kw` (the installed load in kW) is required"));
    }
    let kw = within(c, p, "installed_kw", 0.0, 0.0, 1.0e6)?;
    let pick = a.pick(annex, kw, phases);
    let (category, candidates, note) = match pick.as_ref().and_then(|k| k.first().map(|r| (k, r))) {
        Some((k, r)) => {
            let cat = json!({
                "name": r.name,
                "breaker_a": r.breaker,
                "connection_mm2": r.connection,
                "entry_mm2": r.entry,
                "earthing_mm2": r.earthing,
                "measurement": r.measurement,
                "junction_box": r.junction_box,
            });
            (cat, json!(k.iter().map(|r| r.name.as_str()).collect::<Vec<_>>()), Value::Null)
        }
        None => match annex.primary_above.filter(|limit| kw > *limit) {
            Some(limit) => (Value::Null, json!([]), json!(a.primary_note.replace("{kw}", &limit.to_string()))),
            None => {
                let last = annex.rows.iter().map(|r| r.up_to).fold(0.0, f64::max);
                (
                    Value::Null,
                    json!([]),
                    json!(format!("above the last category of Anexo {}: up to {last} kW of installed load", annex.annex)),
                )
            }
        },
    };
    Ok(json!({
        "utility": utility,
        "source": source,
        "annex": annex.annex,
        "network": annex.network,
        "installed_kw": kw,
        "phases": phases,
        "category": category,
        "candidates": candidates,
        "category_note": note,
        "demand_kva": demand_kva,
        "demand_note": a.demand_note,
        "not_covered": a.not_covered,
    }))
}

/// `demand` by one table (Celesc's N-321.0001): a unit is classed by its installed load (items 5.3.2.1 to 5.3.2.4, Tabela 01), and
/// a demand where a three-phase unit needs one is the designer's (Tabela 01, note 1), so it frames the supply and carries the
/// designer's demand.
pub(super) fn demand_by_table(p: &Value, utility: &str, source: &str, t: &crate::demand::ByTable) -> R {
    let c = "demand";
    const KEYS: &[&str] = &["utility", "network", "installed_kw", "phases", "demand_kva"];
    if let Some(k) = p.as_object().and_then(|o| o.keys().find(|k| !KEYS.contains(&k.as_str()))) {
        return Err(bad(c, format!("`{k}` isn't one of {utility}'s parameters: {}", KEYS.join(", "))));
    }
    let names = t.network_names();
    let name = choice(c, p, "network", &names, names.first().copied().unwrap_or_default())?;
    let network =
        t.networks.iter().find(|n| n.network == name).ok_or_else(|| bad(c, format!("`network` is one of {}", names.join(", "))))?;
    let phases = unit_phases(c, p)?;
    if let Some(ph) = phases
        && !network.rows.iter().any(|r| r.phases == ph)
    {
        let served: Vec<&str> = t.networks.iter().filter(|n| n.rows.iter().any(|r| r.phases == ph)).map(|n| n.network.as_str()).collect();
        return Err(bad(
            c,
            format!("a {name} V network serves no {ph}-phase unit (Tabela {}); take `network`: {}", t.table, served.join(" or ")),
        ));
    }
    if absent(p.get("installed_kw")) {
        return Err(bad(c, "`installed_kw` (the installed load in kW) is required"));
    }
    let kw = within(c, p, "installed_kw", 0.0, 0.0, 1.0e6)?;
    let demand_kva = match p.get("demand_kva").filter(|v| !v.is_null()) {
        None => None,
        Some(_) => Some(within(c, p, "demand_kva", 0.0, 0.0, 1.0e6)?),
    };
    let (category, note) = match t.pick(network, kw, phases) {
        Some(r) => {
            let printed = r.demand_up_to.map(|hi| (r.demand_over.unwrap_or(0.0), hi));
            let cat = json!({
                "name": r.name,
                "installed_kw": {"over": r.over, "up_to": r.up_to},
                "demand_kva": printed.map(|(lo, hi)| json!({"over": lo, "up_to": hi})),
                "breaker_a": r.breaker,
                "phases": r.phases,
                "wires": r.wires,
                "connection_mm2": r.connection,
                "entry_mm2": r.entry,
                "earthing_mm2": r.earthing,
            });
            let note = match (printed, demand_kva) {
                (Some((_, hi)), Some(dk)) if dk > hi => {
                    json!(format!("the designer's demand, {dk} kVA, is above the {hi} kVA printed beside {}", r.name))
                }
                _ if r.breaker >= t.asks_demand_from_breaker => json!(t.asks_demand_note),
                _ => Value::Null,
            };
            (cat, note)
        }
        None => (Value::Null, json!(network.beyond)),
    };
    Ok(json!({
        "utility": utility,
        "source": source,
        "table": t.table,
        "network": name,
        "installed_kw": kw,
        "phases": phases,
        "category": category,
        "category_note": note,
        "demand_kva": demand_kva,
        "demand_note": t.demand_note,
        "not_covered": t.not_covered,
    }))
}

pub(super) fn building_demand(s: &mut Session, p: &Value) -> R {
    use crate::building_demand::{self as bd, Group, Input};
    let c = "building_demand";
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(c, p, &["standard", "utility", "dwellings", "common", "common_demand", "special", "commercial", "premises", "as_printed"])?;
    let names = || bd::methods().iter().map(|m| m.standard.as_str()).collect::<Vec<_>>().join(", ");
    let utilities = || bd::methods().iter().flat_map(|m| m.utilities.iter().map(String::as_str)).collect::<Vec<_>>().join(", ");
    // The project's method (its utility's amendment or its country's code, as it changed them) where it names none, or names
    // the project's own; else BIMCraft's by the standard's or the utility's name.
    let project = s.model.section_as::<bd::Method>(crate::codes::Discipline::Electrical, "building_demand").filter(|(_, own)| *own);
    let project = project.map(|(m, _)| m);
    let (standard_asked, utility_asked) = (string(c, p, "standard")?, string(c, p, "utility")?);
    if standard_asked.is_some() && utility_asked.is_some() {
        return Err(bad(c, "give `standard` or `utility`, not both"));
    }
    use crate::codes::{Identity, MethodFor};
    let who = standard_asked.as_deref().map(Identity::Standard).or(utility_asked.as_deref().map(Identity::Utility));
    // Of the project's amendments' own methods, wherever they stand, the one on top for the standard or utility asked (a
    // utility under another answers by its own), the project's or BIMCraft's: a copy under BIMCraft's own is passed over.
    // A layer over it whose method for it can't be read is refused, not passed over; naming neither, the one on top.
    let on_top = s
        .model
        .method_for::<bd::Method>(crate::codes::Discipline::Electrical, "building_demand", "standard", who.as_slice())
        .map_err(|(code, _)| match who {
            Some(w) => bad(c, format!("{code}'s method for `{}` can't be read: reset it in Manage > Building Codes, or fix it", w.name())),
            None => bad(c, format!("{code}'s method can't be read: reset it in Manage > Building Codes, or fix it")),
        })?
        .map(|(m, _, own, _)| (m, own));
    let m: Held<bd::Method> = match who {
        Some(w) => match project.filter(|m| m.is_for(&w)).map(|m| (m, true)).or(on_top) {
            Some((m, true)) => Held::Project(Box::new(m)),
            // BIMCraft's on top, for a utility: its method of that standard.
            Some((m, false)) if matches!(w, Identity::Utility(_)) && bd::methods().iter().any(|x| x.standard == m.standard) => {
                Held::Library(
                    bd::methods().iter().find(|x| x.standard == m.standard).ok_or_else(|| bad(c, format!("no method `{}`", m.standard)))?,
                )
            }
            _ => Held::Library(bd::methods().iter().find(|m| m.is_for(&w)).ok_or_else(|| match w {
                Identity::Standard(s) => bad(c, format!("no method `{s}` in the building codes: {}", names())),
                Identity::Utility(u) => {
                    bad(c, format!("no method for the utility `{u}` yet: {}; or a `standard`: {}", utilities(), names()))
                }
            })?),
        },
        None => match project {
            Some(m) => Held::Project(Box::new(m)),
            None => {
                return Err(bad(
                    c,
                    format!(
                        "give the `utility` ({}) or the `standard` ({}), or hold the project to a utility's or a country's code in Building Codes",
                        utilities(),
                        names()
                    ),
                ));
            }
        },
    };
    let m = &*m;
    let list = match p.get("dwellings") {
        Some(Value::Array(a)) if !a.is_empty() && a.len() <= 1000 => a,
        _ => return Err(bad(c, "`dwellings` is a list of 1 to 1000 groups of dwellings alike, each {count, area | demand | grade}")),
    };
    let mut dwellings = Vec::new();
    for (i, g) in list.iter().enumerate() {
        let at = |e: String| format!("dwellings[{i}]: {e}");
        if !g.is_object() {
            return Err(bad(c, at("it must be an object".into())));
        }
        only(c, g, &["count", "area", "demand", "grade"]).map_err(at)?;
        let count = g
            .get("count")
            .and_then(Value::as_u64)
            .filter(|n| (1..=100_000).contains(n))
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| bad(c, at("`count` is a whole number from 1 to 100000".into())))?;
        let number = |key: &str, hi: f64| -> Result<Option<f64>, String> {
            match g.get(key).filter(|v| !v.is_null()) {
                None => Ok(None),
                Some(_) => within(c, g, key, 0.0, f64::MIN_POSITIVE, hi).map(Some).map_err(at),
            }
        };
        dwellings.push(Group {
            count,
            area: number("area", 1.0e5)?,
            demand: number("demand", 1.0e4)?,
            grade: string(c, g, "grade").map_err(at)?,
        });
    }
    let by_key = |key: &str, hi: f64| -> Result<Vec<(String, f64)>, String> {
        match p.get(key) {
            v if absent(v) => Ok(Vec::new()),
            Some(Value::Object(o)) if o.len() <= 100 => {
                o.keys().map(|k| within(c, &p[key], k, 0.0, 0.0, hi).map(|x| (k.clone(), x)).map_err(|e| format!("{key}: {e}"))).collect()
            }
            _ => Err(bad(c, format!("`{key}` is an object of at most 100 entries, each a name and a number"))),
        }
    };
    let input = Input {
        dwellings,
        common: by_key("common", 1.0e6)?,
        common_demand: within(c, p, "common_demand", 0.0, 0.0, 1.0e6)?,
        special: within(c, p, "special", 0.0, 0.0, 1.0e6)?,
        commercial: within(c, p, "commercial", 0.0, 0.0, 1.0e6)?,
        premises: by_key("premises", 1.0e7)?,
        as_printed: flag(c, p, "as_printed")?,
    };
    let o = bd::compute(m, &input).map_err(|e| bad(c, e))?;
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0 + 0.0;
    let mut sources = vec![m.source.clone(), m.dwelling.source.clone(), m.diversity.source.clone(), m.factor_source.clone()];
    if o.mean_area.is_some_and(|a| m.dwelling.by_area.last().is_some_and(|l| a > l.0)) {
        sources.extend(m.dwelling.above.iter().map(|a| a.source.clone()));
    }
    sources.extend(m.common.iter().filter(|x| input.common.iter().any(|(k, _)| *k == x.class)).map(|x| x.source.clone()));
    sources.extend(m.premises.iter().filter(|x| input.premises.iter().any(|(k, _)| *k == x.use_)).map(|x| x.source.clone()));
    sources.extend(m.entrance.iter().map(|e| e.source.clone()));
    Ok(json!({
        "standard": m.standard,
        "country": m.country,
        "unit": m.unit,
        "dwellings": o.dwellings,
        "mean_area": o.mean_area.map(r3),
        "per_dwelling": r3(o.per_dwelling),
        "raised_to_least": o.raised,
        "diversity": r3(o.diversity),
        "coefficient": o.coefficient,
        "factor": m.factor,
        "terms": {
            "dwellings": r3(o.terms.dwellings),
            "common": r3(o.terms.common),
            "special": r3(o.terms.special),
            "commercial": r3(o.terms.commercial),
            "premises": r3(o.terms.premises),
        },
        "demand": r3(o.demand),
        "entrance": o.entrance.map(|e| json!({"over": e.over, "up_to": e.up_to, "breaker_a": e.breaker_a, "columns": e.columns})),
        "errata": o.errata.iter().map(|e| json!({"at": e.at, "printed": e.printed, "value": e.value, "why": e.why})).collect::<Vec<_>>(),
        "sources": sources,
        "notes": m.notes,
        "not_covered": m.not_covered,
    }))
}

/// `demand` for a utility whose categories are data (a building code's `entrance` section, `entrance.rs`): its table for the supply system
/// and the use frames the unit by the installed load and the designer's demand, as the table prints them, with a member's own changes.
pub(super) fn demand_table(p: &Value, name: &str, u: &crate::entrance::Utility, member: Option<&crate::entrance::Member>) -> R {
    use crate::entrance::{self as e, Unit};
    let c = "demand";
    const KEYS: &[&str] = &["utility", "system", "entrance", "installed_kw", "demand_kva", "phases"];
    if let Some(k) = p.as_object().and_then(|o| o.keys().find(|k| !KEYS.contains(&k.as_str()))) {
        return Err(bad(c, format!("`{k}` isn't one of {}'s parameters: {}", u.id, KEYS.join(", "))));
    }
    let uses = u.uses();
    let use_ = choice(c, p, "entrance", &uses, uses.first().copied().unwrap_or("individual"))?;
    let systems = u.systems(use_, member);
    // A table the standard gives only some members is refused to the others, by name, rather than given them.
    let refused = member
        .zip(p.get("system").and_then(Value::as_str))
        .and_then(|(m, asked)| u.table(asked, use_).filter(|t| !t.is_for(Some(m))).map(|t| (m, asked, t)));
    if let Some((m, asked, t)) = refused {
        return Err(bad(
            c,
            format!("{}'s {asked} table ({}) is only for {}; {}'s are {}", u.id, t.source, t.members.join(", "), m.id, systems.join(", ")),
        ));
    }
    let system = choice(c, p, "system", &systems, systems.first().copied().unwrap_or(""))?;
    let Some(table) = u.table(system, use_) else {
        return Err(bad(c, format!("{} has no table for {system} {use_}", u.id)));
    };
    let phases = match p.get("phases").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => match v.as_u64() {
            Some(n @ 1..=3) => Some(n as u8),
            _ => return Err(bad(c, format!("`phases` is 1, 2 or 3, got {v}"))),
        },
    };
    let number = |key: &str| -> Result<Option<f64>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            _ => within(c, p, key, 0.0, 0.0, 1.0e6).map(Some),
        }
    };
    let unit = Unit { installed_kw: number("installed_kw")?, demand_kva: number("demand_kva")?, phases };
    if unit.installed_kw.is_none() && unit.demand_kva.is_none() {
        return Err(bad(c, "`installed_kw` (the installed load in kW) or `demand_kva` (the designer's demand) is required"));
    }
    let pick = e::pick(table, member, unit);
    let range = |r: Option<e::Range>| r.map(|r| json!({"over": r.over, "up_to": r.up_to}));
    let category = pick.category.as_ref().map(|r| {
        json!({
            "name": r.name,
            "phases": r.phases,
            "installed_kw": range(r.installed_kw),
            "demand_kva": range(r.demand_kva),
            "breaker_a": r.breaker_a,
            "measurement": r.measurement,
            "columns": r.columns,
        })
    });
    let note = if pick.category.is_some() {
        Value::Null
    } else if !pick.needs.is_empty() {
        let names: Vec<&str> = pick.needs.iter().map(|(n, _)| n.as_str()).collect();
        let what: Vec<&str> = pick.needs.iter().map(|(_, w)| *w).fold(Vec::new(), |mut a, w| {
            if !a.contains(&w) {
                a.push(w);
            }
            a
        });
        json!(format!("{} go by {}: give it to pick one", names.join(", "), what.join(" and ")))
    } else {
        json!(format!("no category of {} {system} holds the unit as given; past the table it is the utility's to decide", u.standard))
    };
    let explained: serde_json::Map<String, Value> = match &category {
        Some(_) => {
            pick.category.iter().flat_map(|r| r.columns.keys()).filter_map(|k| u.columns.get(k).map(|v| (k.clone(), json!(v)))).collect()
        }
        None => serde_json::Map::new(),
    };
    Ok(json!({
        "utility": name.to_uppercase(),
        "group": member.map(|_| u.id.as_str()),
        "source": u.source,
        "table": table.source,
        "rule": u.rule,
        "system": system,
        "entrance": use_,
        "installed_kw": unit.installed_kw,
        "demand_kva": unit.demand_kva,
        "phases": phases,
        "category": category,
        "candidates": pick.candidates,
        "category_note": note,
        "changed_by": pick.changed_by,
        "columns": explained,
        "notes": u.notes,
        "demand_note": "the standard leaves the demand to the designer by its own method; it is carried as given",
        "not_covered": u.not_covered,
    }))
}

pub(super) fn demand(s: &mut Session, p: &Value) -> R {
    use crate::demand::{self as d, Air, Load, Motor, OtherUse, Special};
    let c = "demand";
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(
        c,
        p,
        &[
            "utility",
            "building",
            "system",
            "area",
            "outlets",
            "lighting_points",
            "lighting_outlets",
            "heaters",
            "boilers",
            "appliances",
            "stoves",
            "air_conditioners",
            "air_use",
            "motors",
            "special",
            "hydromassage",
            "network",
            "installed_kw",
            "demand_current_a",
            "phases",
            "demand_kva",
            "entrance",
        ],
    )?;
    use crate::codes::{Identity, MethodFor};
    let electrical = crate::codes::Discipline::Electrical;
    let given = string(c, p, "utility")?;
    // Not given: the utility of the method on top (its entrance's or its unit demand's; the entrance in one layer).
    let on_top = if given.is_some() {
        None
    } else {
        [
            s.model.held_for::<crate::entrance::Utility>(electrical, "entrance", "rule", &[]).map(|(u, .., at)| (at, u.id)),
            s.model.held_for::<d::Standard>(electrical, "unit_demand", "method", &[]).map(|(u, .., at)| (at, u.utility)),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(at, _)| *at)
        .map(|(_, id)| id)
    };
    // Not given, and no method that reads holds one: a method that can't be read is said, not taken for none.
    if given.is_none() && on_top.is_none() {
        let broken = [
            s.model.unreadable_for::<crate::entrance::Utility>(electrical, "entrance", &[], None),
            s.model.unreadable_for::<d::Standard>(electrical, "unit_demand", &[], None),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(_, at)| *at);
        if let Some((code, _)) = broken {
            return Err(bad(c, format!("{code}'s method can't be read: reset it in Manage > Building Codes, or fix it")));
        }
    }
    let utility = given.or(on_top).ok_or_else(|| {
        bad(
            c,
            format!(
                "`utility` is required: {}, {}; or hold the project to a utility's code in Manage > Building Codes",
                d::names().join(", "),
                crate::entrance::names().join(", ")
            ),
        )
    })?;
    // The utility's method, of the layers that hold one for it (its service entrance, by its id or a member's, or its unit
    // demand, the project's or BIMCraft's), the one on top: never another utility's layered with it, never a version under
    // another of its own. A member of a group of utilities answers by its group's methods too (its unit demand is the group's).
    let asked = Identity::Utility(&utility);
    let groups: Vec<String> = s
        .model
        .held_wholes_at::<crate::entrance::Utility>(electrical, "entrance", "rule")
        .into_iter()
        .filter(|(u, ..)| u.names("members").into_iter().any(|m| asked.is(m)))
        .map(|(u, ..)| u.id)
        .chain(crate::entrance::find(&utility).filter(|(_, m)| m.is_some()).map(|(u, _)| u.id.clone()))
        .collect();
    let by_unit: Vec<Identity> = std::iter::once(asked).chain(groups.iter().map(|g| Identity::Utility(g))).collect();
    let entrance = s.model.held_for::<crate::entrance::Utility>(electrical, "entrance", "rule", &[asked]);
    let unit = s.model.held_for::<d::Standard>(electrical, "unit_demand", "method", &by_unit);
    // A layer whose method for this utility can't be read, over the one that would answer: refused, never passed over. Of
    // the two, the one higher up is named.
    let answering = entrance.as_ref().map(|e| e.3).into_iter().chain(unit.as_ref().map(|u| u.3)).min();
    let unreadable = [
        s.model.unreadable_for::<crate::entrance::Utility>(electrical, "entrance", &[asked], answering),
        s.model.unreadable_for::<d::Standard>(electrical, "unit_demand", &by_unit, answering),
    ]
    .into_iter()
    .flatten()
    .min_by_key(|(_, at)| *at);
    if let Some((code, _)) = unreadable {
        return Err(bad(c, format!("{code}'s method for `{utility}` can't be read: reset it in Manage > Building Codes, or fix it")));
    }
    if let Some((u, _, _, at)) = &entrance
        && unit.as_ref().is_none_or(|(.., under)| at <= under)
    {
        let member = u.members.iter().find(|m| m.id.eq_ignore_ascii_case(&utility));
        return demand_table(p, &utility, u, member);
    }
    let project = unit.and_then(|(u, source, own, _)| match own {
        true => Some((u, source.unwrap_or_else(|| "changed in this project".into()))),
        // BIMCraft's on top: its own, with its own source.
        false => d::find(&utility).cloned(),
    });
    if project.is_none()
        && let Some((u, member)) = crate::entrance::find(&utility)
    {
        return demand_table(p, &utility, u, member);
    }
    let Some((standard, source)) = project.or_else(|| d::find(&utility).cloned()) else {
        return Err(bad(
            c,
            format!(
                "there are no tables for `{utility}` yet, only {} and {}: they are the utility's own, added as a building code from its standard",
                d::names().join(", "),
                crate::entrance::names().join(", ")
            ),
        ));
    };
    let utility = standard.utility.clone();
    let source = source.as_str();
    let g = match &standard.method {
        d::Method::Annexes(a) => return demand_by_annexes(p, &utility, source, a),
        d::Method::Table(t) => return demand_by_table(p, &utility, source, t),
        d::Method::Terms(g) => g,
    };
    let residential = choice(c, p, "building", &["residential", "other"], "residential")? == "residential";
    if let Some(k) =
        ["network", "installed_kw", "demand_current_a", "phases", "demand_kva", "entrance"].iter().find(|k| p.get(**k).is_some())
    {
        return Err(bad(
            c,
            format!("`{k}` is for a utility that frames a supply by installed load: {utility}'s standard takes the loads of its examples"),
        ));
    }
    let systems = g.systems();
    let system = choice(c, p, "system", &systems, systems.first().copied().unwrap_or_default())?;
    let area = match p.get("area").filter(|v| !v.is_null()) {
        None => None,
        Some(_) => Some(within(c, p, "area", 0.0, 0.0, 1.0e6)?),
    };
    let count = |v: &Value, key: &str, hi: f64| -> Result<u32, String> {
        match v.get(key).filter(|x| !x.is_null()) {
            None => Ok(1),
            Some(x) => x
                .as_u64()
                .filter(|n| (*n as f64) <= hi)
                .map(|n| n as u32)
                .ok_or_else(|| bad(c, format!("`{key}` must be a whole number up to {hi}, got {x}"))),
        }
    };
    let whole = |key: &str, default: u32| -> Result<u32, String> {
        match p.get(key).filter(|v| !v.is_null()) {
            None => Ok(default),
            Some(x) => x
                .as_u64()
                .filter(|n| *n <= 100_000)
                .map(|n| n as u32)
                .ok_or_else(|| bad(c, format!("`{key}` must be a whole number up to 100000, got {x}"))),
        }
    };
    let outlets = match p.get("outlets").filter(|v| !v.is_null()) {
        None => None,
        Some(_) => Some(whole("outlets", 0)?),
    };
    let lighting_points = whole("lighting_points", 0)?;
    let list = |key: &str| -> Result<Vec<Value>, String> {
        match p.get(key).filter(|v| !v.is_null()) {
            None => Ok(Vec::new()),
            Some(Value::Array(a)) if a.len() <= 1000 => Ok(a.clone()),
            Some(v) => Err(bad(c, format!("`{key}` must be a list of at most 1000 items, got {v}"))),
        }
    };
    let loads = |key: &str, field: &str| -> Result<Vec<Load>, String> {
        list(key)?
            .iter()
            .map(|v| {
                let o = v.as_object().ok_or_else(|| bad(c, format!("`{key}` holds objects, got {v}")))?;
                if let Some(k) = o.keys().find(|k| ![field, "count"].contains(&k.as_str())) {
                    return Err(bad(c, format!("`{key}`: unknown parameter `{k}`")));
                }
                Ok(Load {
                    w: within(c, v, field, f64::NAN, 0.0, 1.0e8).map_err(|e| format!("{e} (in `{key}`)"))?,
                    count: count(v, "count", 100_000.0)?,
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .and_then(|l| {
                if l.iter().any(|x| x.w.is_nan()) { Err(bad(c, format!("`{key}`: `{field}` (watts) is required for each"))) } else { Ok(l) }
            })
    };
    let other = match p.get("lighting_outlets").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let o = v.as_object().ok_or_else(|| bad(c, "`lighting_outlets` is {use, kw, pf?}"))?;
            if let Some(k) = o.keys().find(|k| !["use", "kw", "pf"].contains(&k.as_str())) {
                return Err(bad(c, format!("`lighting_outlets`: unknown parameter `{k}`")));
            }
            let uses = g.uses();
            let kind = choice(c, v, "use", &uses, "")?;
            if kind.is_empty() {
                return Err(bad(c, format!("`lighting_outlets`: `use` is one of {}", uses.join(", "))));
            }
            let kw = within(c, v, "kw", f64::NAN, 0.0, 1.0e6)?;
            if kw.is_nan() {
                return Err(bad(c, "`lighting_outlets`: `kw` is required"));
            }
            Some(OtherUse { kind: kind.to_string(), kw, pf: within(c, v, "pf", 1.0, 0.1, 1.0)? })
        }
    };
    let mut air = Vec::new();
    for v in list("air_conditioners")? {
        let o = v.as_object().ok_or_else(|| bad(c, format!("`air_conditioners` holds objects, got {v}")))?;
        if let Some(k) = o.keys().find(|k| !["btu", "va", "w", "count"].contains(&k.as_str())) {
            return Err(bad(c, format!("`air_conditioners`: unknown parameter `{k}`")));
        }
        let n = count(&v, "count", 100_000.0)?;
        if o.get("btu").is_some_and(|x| !x.is_null()) {
            let btu = within(c, &v, "btu", 0.0, 0.0, 1.0e6)?;
            let (va, w) = g.window_air(btu).ok_or_else(|| {
                let listed: Vec<String> = g.window_air.iter().map(|r| r.0.to_string()).collect();
                bad(c, format!("`btu` {btu} is not in Tabela 8: {}; or give `va` and `w`", listed.join(", ")))
            })?;
            air.push(Air { va, w, count: n });
        } else {
            let (va, w) = (within(c, &v, "va", f64::NAN, 0.0, 1.0e8)?, within(c, &v, "w", f64::NAN, 0.0, 1.0e8)?);
            if va.is_nan() || w.is_nan() {
                return Err(bad(c, "`air_conditioners`: give `btu` (Tabela 8), or `va` and `w`"));
            }
            air.push(Air { va, w, count: n });
        }
    }
    let mut motors = Vec::new();
    for v in list("motors")? {
        let o = v.as_object().ok_or_else(|| bad(c, format!("`motors` holds objects, got {v}")))?;
        if let Some(k) = o.keys().find(|k| !["cv", "phases", "kva", "kw", "count"].contains(&k.as_str())) {
            return Err(bad(c, format!("`motors`: unknown parameter `{k}`")));
        }
        let n = count(&v, "count", 100_000.0)?;
        if o.get("cv").is_some_and(|x| !x.is_null()) {
            let cv = within(c, &v, "cv", 0.0, 0.0, 1000.0)?;
            let phases = match v.get("phases").and_then(Value::as_u64) {
                Some(x @ (1 | 3)) => x as u32,
                _ => return Err(bad(c, "`motors`: `phases` is 1 or 3 with `cv`")),
            };
            let (kva, kw) = g.motor(cv, phases).ok_or_else(|| {
                let table = if phases == 1 { "13" } else { "14" };
                bad(c, format!("no {cv} cv {phases}-phase motor in Tabela {table}; give `kva` and `kw`"))
            })?;
            motors.push(Motor { kva, kw, count: n });
        } else {
            let (kva, kw) = (within(c, &v, "kva", f64::NAN, 0.0, 1.0e6)?, within(c, &v, "kw", f64::NAN, 0.0, 1.0e6)?);
            if kva.is_nan() || kw.is_nan() {
                return Err(bad(c, "`motors`: give `cv` and `phases` (Tabela 13 or 14), or `kva` and `kw`"));
            }
            motors.push(Motor { kva, kw, count: n });
        }
    }
    let mut special = Vec::new();
    for v in list("special")? {
        let o = v.as_object().ok_or_else(|| bad(c, format!("`special` holds objects, got {v}")))?;
        if let Some(k) = o.keys().find(|k| !["kind", "kw", "count"].contains(&k.as_str())) {
            return Err(bad(c, format!("`special`: unknown parameter `{k}`")));
        }
        let kinds = g.special_kinds();
        let kind = choice(c, &v, "kind", &kinds, "")?;
        if kind.is_empty() {
            return Err(bad(c, format!("`special`: `kind` is one of {}", kinds.join(", "))));
        }
        let kind = kind.to_string();
        let kw = within(c, &v, "kw", f64::NAN, 0.0, 1.0e6)?;
        if kw.is_nan() {
            return Err(bad(c, "`special`: `kw` is required"));
        }
        special.push(Special { kind, kw, count: count(&v, "count", 100_000.0)? });
    }
    let input = d::Input {
        residential,
        area,
        outlets,
        lighting_points,
        other,
        heaters: loads("heaters", "w")?,
        boilers: loads("boilers", "w")?,
        appliances: loads("appliances", "w")?,
        stoves: loads("stoves", "w")?,
        air,
        motors,
        special,
        hydro: loads("hydromassage", "w")?,
        commercial_air: choice(c, p, "air_use", &["residential", "commercial"], "residential")? == "commercial",
    };
    let o = g.compute(&input).map_err(|e| bad(c, e))?;
    let r6 = |x: f64| (x * 1.0e6).round() / 1.0e6 + 0.0;
    let cat = g.category(system, o.installed_kw, o.demand_kva);
    let (category, note) = match cat {
        Some(k) => (
            json!({"name": k.name, "breaker_a": k.breaker, "cable_mm2": k.cable, "aluminium_mm2": k.aluminium, "conduit_mm": k.conduit, "earthing_mm2": k.earthing, "phases": k.phases}),
            Value::Null,
        ),
        None if o.installed_kw > g.primary_above => (
            Value::Null,
            json!(format!("above {} kW the utility serves at primary voltage, which this standard does not cover", g.primary_above)),
        ),
        None => (Value::Null, json!("the demand is above the last category of the table")),
    };
    let t = &o.terms;
    Ok(json!({
        "utility": utility,
        "source": source,
        "installed_kw": r6(o.installed_kw),
        "installed_kw_rounded_up": (o.installed_kw - 1.0e-9).ceil(),
        "lighting_outlets_w": r6(o.lighting_outlets_w),
        "terms_kva": {"a": r6(t.a), "b": r6(t.b), "c": r6(t.c), "d": r6(t.d), "e": r6(t.e), "f": r6(t.f), "g": r6(t.g), "h": r6(t.h), "i": r6(t.i)},
        "demand_kva": r6(o.demand_kva),
        "demand_kva_rounded_up": (o.demand_kva - 1.0e-9).ceil(),
        "category": category,
        "category_note": note,
        "system": system,
        "not_covered": g.not_covered,
    }))
}

pub(super) fn dps_check(s: &mut Session, p: &Value) -> R {
    use crate::dps::{self, EARTHINGS, Earthing, PURPOSES, Purpose, Region};
    let c = "dps_check";
    let r = rules_of(s, c, "surge", dps::rule_sets())?;
    let regions = r.region_names();
    let signal_names: Vec<&str> = r.signals.iter().map(String::as_str).collect();
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(
        c,
        p,
        &[
            "region",
            "overhead",
            "accepted_risk",
            "risk_to_people",
            "purpose",
            "earthing",
            "neutral",
            "phases",
            "existing",
            "signal_lines",
            "uo",
            "system",
            "before_dr",
        ],
    )?;
    let Some(region) = Region::parse(choice(c, p, "region", &regions, "")?) else {
        return Err(bad(c, format!("`region` is required: {}", regions.join(", "))));
    };
    let line = dps::Line {
        overhead: flag(c, p, "overhead")?,
        region,
        accepted_risk: flag(c, p, "accepted_risk")?,
        risk_to_people: flag(c, p, "risk_to_people")?,
    };
    let purpose = Purpose::parse(choice(c, p, "purpose", PURPOSES, "line")?).unwrap_or(Purpose::Line);
    let earthing = match choice(c, p, "earthing", EARTHINGS, "")? {
        "" => None,
        name => Earthing::parse(name),
    };
    let neutral = if absent(p.get("neutral")) { true } else { flag(c, p, "neutral")? };
    let phases = match p.get("phases").filter(|v| !v.is_null()) {
        None => 3,
        Some(v) => match v.as_u64() {
            Some(n @ (1 | 3)) => n as u32,
            _ => return Err(bad(c, format!("`phases` is 1 or 3, got {v}"))),
        },
    };
    let existing = flag(c, p, "existing")?;
    let before_dr = flag(c, p, "before_dr")?;
    let system = match p.get("system").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => match v.as_str().filter(|x| dps::withstand(&r, x).is_some()) {
            Some(x) => Some(x.to_string()),
            None => return Err(bad(c, format!("`system` is one of {}, got {v}", r.systems().join(", ")))),
        },
    };
    let uo = match p.get("uo").filter(|v| !v.is_null()) {
        None => None,
        Some(_) => Some(within(c, p, "uo", 0.0, 1.0, 1.0e5)?),
    };
    let mut signals = Vec::new();
    match p.get("signal_lines").filter(|v| !v.is_null()) {
        None => {}
        Some(Value::Array(a)) if a.len() <= 1000 => {
            for v in a {
                let kind = v.as_str().filter(|k| dps::signal_required(&r, k).is_some());
                let Some(kind) = kind else {
                    return Err(bad(c, format!("`signal_lines` holds {}, got {v}", signal_names.join(", "))));
                };
                signals.push(json!({
                    "kind": kind,
                    "required": true,
                    "why": dps::signal_required(&r, kind),
                    "where": "at the building's entry or exit",
                    "min_impulse_withstand_kv": r.signal_entry_withstand,
                }));
            }
        }
        Some(v) => return Err(bad(c, format!("`signal_lines` is a list of {}, got {v}", signal_names.join(", ")))),
    }
    let v = dps::required(&r, &line);
    let mut power = Map::new();
    power.insert("required".into(), json!(v.required));
    power.insert("exempt".into(), json!(v.exempt));
    power.insert("reasons".into(), json!(v.reasons));
    if v.required {
        power.insert("purpose".into(), json!(PURPOSES[purpose as usize]));
        power.insert("where".into(), json!(dps::place(&r, purpose, existing)));
        power.insert(
            "short_circuit".into(),
            json!("the DPS withstands the short-circuit current presumed where it is installed, with the overcurrent device that goes with it, and a DPS with spark gaps interrupts the follow current of that point (6.3.5.2.4 e)"),
        );
        if let Some(w) = system.as_deref().and_then(|x| dps::withstand(&r, x).map(|w| (x, w))) {
            power.insert(
                "up".into(),
                json!({
                    "system": w.0,
                    "withstand_kv": {"IV": w.1[0], "III": w.1[1], "II": w.1[2], "I": w.1[3]},
                    "max_up_kv": w.1[2],
                    "why": "the protection level Up must stay under what the equipment of use (category II of Tabela 31) withstands",
                }),
            );
        }
        let mut three = false;
        if let Some(e) = earthing {
            let list = if before_dr { dps::schemes_before_dr(e, neutral) } else { dps::schemes(e, neutral) };
            three = list.contains(&3);
            let text: Vec<Value> = list.iter().map(|s| json!({"scheme": s, "connects": dps::scheme_text(*s, e)})).collect();
            let modes: Vec<Value> = dps::uc_min(&r, e, neutral, uo.unwrap_or(1.0))
                .iter()
                .map(|u| match uo {
                    Some(_) => json!({"between": u.between, "formula": u.formula, "volts": (u.volts * 100.0).round() / 100.0}),
                    None => json!({"between": u.between, "formula": u.formula}),
                })
                .collect();
            power.insert("uc_min".into(), json!({"uo_v": uo, "modes": modes}));
            match dps::subsequent_current(&r, e) {
                Some(dps::Subsequent::AtLeastA(a)) => {
                    power.insert("subsequent_current".into(), json!({"neutral_pe_min_a": a}));
                }
                Some(dps::Subsequent::LikePhaseNeutral) => {
                    power.insert("subsequent_current".into(), json!({"neutral_pe": "the same as the DPS between phase and neutral"}));
                }
                None => {}
            }
            power.insert(
                "connection".into(),
                json!({"earthing": EARTHINGS[e as usize], "neutral": neutral, "schemes": list, "connects": text}),
            );
        }
        let extra = |each: f64, special: f64| {
            let mut o = Map::new();
            o.insert("each_mode".into(), json!(each));
            if three {
                o.insert("neutral_to_pe_in_scheme_3".into(), json!(special));
            }
            Value::Object(o)
        };
        if purpose != Purpose::Direct {
            power.insert(
                "discharge_ka".into(),
                extra(dps::discharge(&r, purpose, false, phases), dps::discharge(&r, purpose, true, phases)),
            );
        }
        if purpose != Purpose::Line {
            power.insert("impulse_ka".into(), extra(dps::impulse(&r, false, phases), dps::impulse(&r, true, phases)));
        }
        power.insert("conductor".into(), json!({"section_mm2": dps::conductor_section(&r, purpose), "max_length_m": r.conductor_length}));
    }
    Ok(json!({
        "power": power,
        "signal": signals,
        "not_covered": "the overcurrent device of the DPS and where it stands (6.3.5.2.5), and the coordination between DPS",
    }))
}

pub(super) fn network(s: &mut Session, p: &Value) -> R {
    let c = "network";
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(c, p, &["system", "level", "tolerance"])?;
    let m = &s.model;
    let system = string(c, p, "system")?;
    let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    let tolerance = within(c, p, "tolerance", crate::network::TOLERANCE, 0.01, crate::network::MAX_TOLERANCE)?;
    let n = crate::network::network(m, system.as_deref(), level, tolerance).map_err(|e| bad(c, e))?;
    let round = |p: [f64; 3]| p.map(|x| (x * 100.0).round() / 100.0 + 0.0);
    use crate::network::Joint;
    let joint = |j: &Joint| match j {
        Joint::RunEnd { run, end } => json!({"pipe": run, "end": if *end { "end" } else { "start" }}),
        Joint::RunSide { run } => json!({"pipe": run, "along": true}),
        Joint::Connector { element, index, domain } => json!({"component": element, "connector": index, "domain": domain}),
    };
    let nodes: Vec<Value> =
        n.nodes.iter().map(|x| json!({"at": round(x.at), "joins": x.joints.iter().map(joint).collect::<Vec<_>>()})).collect();
    let edges: Vec<Value> = n
        .edges
        .iter()
        .map(|e| match e.length {
            Some(l) => json!({"pipe": e.element, "from": e.from, "to": e.to, "length": (l * 100.0).round() / 100.0}),
            None => json!({"through": e.element, "from": e.from, "to": e.to}),
        })
        .collect();
    let groups: Vec<Value> = n.groups.iter().map(|g| json!({"elements": g.elements, "systems": g.systems, "domains": g.domains})).collect();
    let warnings: Vec<Value> =
        n.warnings.iter().map(|w| json!({"kind": w.kind, "at": w.at.map(round), "elements": w.elements, "message": w.message})).collect();
    Ok(json!({"nodes": nodes, "edges": edges, "groups": groups, "open": n.open, "warnings": warnings}))
}

pub(super) fn load_points(s: &mut Session, p: &Value) -> R {
    use crate::loads::{self, KINDS, Kind};
    let c = "load_points";
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(c, p, &["rooms", "alternative", "standard"])?;
    let alternative = flag(c, p, "alternative")?;
    // The project's electrical code's, as it changed them, or a standard named.
    let set = held(s, c, p, ("load_points", "standard"), loads::rule_sets(), |r| r.standard.as_str(), false)?
        .ok_or_else(|| bad(c, "no load points in the building codes"))?;
    let round = |x: f64| (x * 100.0).round() / 100.0 + 0.0;
    // (name, kind, area m2, perimeter m, points, kind given)
    let mut input: Vec<(String, Kind, f64, f64, Option<u32>, bool)> = Vec::new();
    // The lighting points each room has, where the model draws any.
    let mut lit: Vec<Option<u32>> = Vec::new();
    let mut skipped = Vec::new();
    let mut counted = (false, false);
    match p.get("rooms").filter(|v| !absent(Some(v))) {
        None => {
            let m = &s.model;
            let rooms = crate::rooms::Rooms::new(m);
            let (outlets, lights) = drawn_points(m, &rooms);
            counted = (outlets.is_some(), lights.is_some());
            let count = |by: &Option<BTreeMap<Id, u32>>, id: Id| by.as_ref().map(|by| by.get(&id).copied().unwrap_or(0));
            for (id, e) in m.elements.iter() {
                let Element::Room(r) = e else { continue };
                match rooms.region_at(r, RoomArea::Finish) {
                    Some(g) => {
                        let area = g.area() / 1.0e6;
                        input.push((r.name.clone(), set.kind_of(&r.name), area, g.perimeter() / 1000.0, count(&outlets, *id), false));
                        lit.push(count(&lights, *id));
                    }
                    None => skipped.push(json!({"id": id, "name": r.name, "why": "not enclosed by walls"})),
                }
            }
        }
        Some(Value::Array(a)) if a.len() <= 5000 => {
            for (i, r) in a.iter().enumerate() {
                let at = |e: String| format!("rooms[{i}]: {e}");
                let o = r.as_object().ok_or_else(|| bad(c, format!("rooms[{i}] must be an object")))?;
                if let Some(k) = o.keys().find(|k| !["name", "area", "perimeter", "kind", "points"].contains(&k.as_str())) {
                    return Err(bad(c, format!("rooms[{i}]: unknown parameter `{k}`")));
                }
                let name = string(c, r, "name").map_err(at)?.unwrap_or_default();
                if name.chars().count() > MAX_TEXT {
                    return Err(bad(c, format!("rooms[{i}]: `name` is longer than {MAX_TEXT} characters")));
                }
                let area = within(c, r, "area", f64::NAN, 0.0, 1.0e6).map_err(at)?;
                let perimeter = within(c, r, "perimeter", f64::NAN, 0.0, MAX_COORD).map_err(at)?;
                if area.is_nan() || perimeter.is_nan() {
                    return Err(bad(c, format!("rooms[{i}]: `area` (m²) and `perimeter` (mm) are required")));
                }
                let given = choice(c, r, "kind", KINDS, "").map_err(at)?;
                let points = match r.get("points") {
                    v if absent(v) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .filter(|n| *n <= 1000)
                            .ok_or_else(|| bad(c, format!("rooms[{i}]: `points` must be a whole number from 0 to 1000, got {v}")))?
                            as u32,
                    ),
                    None => None,
                };
                let kind = Kind::parse(given).unwrap_or_else(|| set.kind_of(&name));
                input.push((name, kind, area, perimeter / 1000.0, points, !given.is_empty()));
            }
        }
        Some(v) => return Err(bad(c, format!("`rooms` must be a list of at most 5000 rooms, got {v}"))),
    }
    let rooms: Vec<loads::Room> =
        input.iter().map(|r| loads::Room { name: &r.0, kind: r.1, area: r.2, perimeter: r.3, provided: r.4 }).collect();
    let t = set.total(&rooms, alternative);
    let mut list = Vec::new();
    let mut all_ok = true;
    for (i, (r, sh)) in input.iter().zip(&t.rooms).enumerate() {
        let mut o = Map::new();
        o.insert("name".into(), json!(r.0));
        o.insert("kind".into(), json!(r.1.key()));
        o.insert("area_m2".into(), json!(round(r.2)));
        o.insert("perimeter_m".into(), json!(round(r.3)));
        let lights = lit.get(i).copied().flatten();
        o.insert("lighting_points".into(), json!(lights.unwrap_or(1)));
        o.insert("lighting_va".into(), json!(sh.lighting_va));
        o.insert("tug_minimum".into(), json!(sh.minimum));
        o.insert("tug_points".into(), json!(sh.points));
        o.insert("tug_va".into(), json!(sh.tug_va));
        if sh.counter_outlets > 0 {
            o.insert("counter_outlets".into(), json!(sh.counter_outlets));
        }
        let ok = sh.points >= sh.minimum && lights.is_none_or(|n| n >= 1);
        all_ok &= ok;
        o.insert("ok".into(), json!(ok));
        o.insert("source".into(), json!(set.room(r.1).source));
        if r.1 == Kind::Other && !r.5 {
            o.insert("note".into(), json!("the name says no kind of room: treated as `other`; give `kind`"));
        }
        list.push(Value::Object(o));
    }
    Ok(json!({
        "standard": set.standard,
        "standard_source": set.source,
        "lighting_source": set.lighting.source,
        "rooms": list,
        "skipped": skipped,
        "lighting_va": t.lighting_va,
        "tug_va": t.tug_va,
        "total_va": t.lighting_va + t.tug_va,
        "wet_points": t.wet_points,
        "alternative_possible": t.alternative_possible,
        "alternative_applied": t.alternative_applied,
        "ok": all_ok,
        "counted": {"outlets": counted.0, "lighting": counted.1},
        "not_covered": "the exceptions to the lighting point and to a veranda's outlet, the placement of the outlets (near the lavatory, over a counter, up to 0.80 m outside the door of a room of 2.25 m² or less) and the TUE",
    }))
}

/// How many of something stand in each room, by the room's id.
pub(super) type PerRoom = BTreeMap<Id, u32>;

/// The power outlets and the luminaires standing in each room of `m` (in the last phase, of the primary design options), by
/// the room's id: `None` for a category of which the model has none standing anywhere, so a model that draws no outlets is
/// taken to have the least, as `rooms` without `points` is. Every outlet counts, a specific-use one too.
pub(super) fn drawn_points(m: &Model, rooms: &crate::rooms::Rooms) -> (Option<PerRoom>, Option<PerRoom>) {
    use crate::phasing::{self, Status};
    let last = m.phases.len().saturating_sub(1);
    let shown = crate::graphics::Graphics::default();
    let (mut outlets, mut lights): (Option<PerRoom>, Option<PerRoom>) = (None, None);
    for e in m.elements.values() {
        let Element::Component(c) = e else { continue };
        let by = match m.families.get(&c.family).map(|f| f.category) {
            Some(crate::family::Category::Outlet) => &mut outlets,
            Some(crate::family::Category::Lighting) => &mut lights,
            _ => continue,
        };
        if !matches!(phasing::status(m, e, last), Some(Status::New | Status::Existing)) || !phasing::option_shown(m, &shown, e) {
            continue;
        }
        let by = by.get_or_insert_with(BTreeMap::new);
        if let Some(room) = rooms.component(c) {
            *by.entry(room).or_insert(0) += 1;
        }
    }
    (outlets, lights)
}

pub(super) fn dr_check(s: &mut Session, p: &Value) -> R {
    use crate::dr::{self, KINDS, PLACES, Place};
    let c = "dr_check";
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(c, p, &["circuits", "building", "standard"])?;
    let set = held(s, c, p, ("rcd", "standard"), dr::rule_sets(), |r| r.standard.as_str(), false)?
        .ok_or_else(|| bad(c, "no residual-current device rules in the building codes"))?;
    let residential = choice(c, p, "building", &["residential", "other"], "residential")? == "residential";
    let list = match p.get("circuits") {
        Some(Value::Array(a)) if !a.is_empty() && a.len() <= 5000 => a,
        _ => return Err(bad(c, "`circuits` is a list of 1 to 5000 circuits, each {name, points: [...]}")),
    };
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let at = |e: String| format!("circuits[{i}]: {e}");
        let o = item.as_object().ok_or_else(|| bad(c, format!("circuits[{i}] must be an object")))?;
        if let Some(k) = o.keys().find(|k| !["name", "points", "residual", "it_continuity"].contains(&k.as_str())) {
            return Err(bad(c, format!("circuits[{i}]: unknown parameter `{k}`")));
        }
        let name = string(c, item, "name").map_err(at)?.unwrap_or_else(|| format!("#{}", i + 1));
        if name.chars().count() > MAX_TEXT {
            return Err(bad(c, format!("circuits[{i}]: `name` is longer than {MAX_TEXT} characters")));
        }
        let pts = match item.get("points") {
            Some(Value::Array(a)) if !a.is_empty() && a.len() <= 1000 => a,
            _ => return Err(bad(c, format!("circuits[{i}]: `points` is a list of 1 to 1000 points"))),
        };
        let mut points = Vec::new();
        for (j, pt) in pts.iter().enumerate() {
            let at = |e: String| format!("circuits[{i}].points[{j}]: {e}");
            let po = pt.as_object().ok_or_else(|| bad(c, at("it must be an object".into())))?;
            if let Some(k) = po.keys().find(|k| !["place", "kind", "rating", "height", "outdoor"].contains(&k.as_str())) {
                return Err(bad(c, at(format!("unknown parameter `{k}`"))));
            }
            let place = Place::parse(choice(c, pt, "place", PLACES, "").map_err(at)?);
            let kind = dr::Kind::parse(choice(c, pt, "kind", KINDS, "").map_err(at)?);
            let (Some(place), Some(kind)) = (place, kind) else {
                return Err(bad(c, at(format!("`place` ({}) and `kind` ({}) are required", PLACES.join(", "), KINDS.join(", ")))));
            };
            let optional = |key: &str, hi: f64| -> Result<Option<f64>, String> {
                match pt.get(key).filter(|v| !v.is_null()) {
                    None => Ok(None),
                    Some(_) => within(c, pt, key, 0.0, 0.0, hi).map(Some).map_err(at),
                }
            };
            points.push(dr::Point {
                place,
                kind,
                rating: optional("rating", 1.0e6)?,
                height: optional("height", MAX_COORD)?,
                outdoor: flag(c, pt, "outdoor").map_err(at)?,
            });
        }
        let residual = match item.get("residual").filter(|v| !v.is_null()) {
            None => None,
            Some(_) => Some(within(c, item, "residual", 0.0, 0.0, 1.0e6).map_err(at)?),
        };
        let circuit = dr::Circuit { points, residual, it_continuity: flag(c, item, "it_continuity").map_err(at)? };
        let v = set.check(&circuit, residential);
        if v.ok == Some(false) {
            missing.push(name.clone());
        }
        out.push(json!({
            "name": name,
            "required": v.required,
            "exempt": v.exempt,
            "reasons": v.reasons,
            "sources": v.sources,
            "residual_ma": residual,
            "ok": v.ok,
        }));
    }
    Ok(json!({
        "standard": set.standard,
        "standard_source": set.source,
        "circuits": out,
        "missing": missing,
        "max_residual_ma": set.max_residual_ma,
        "max_outlet_a": set.max_outlet_a,
        "building": if residential { "residential" } else { "other" },
        "not_covered": set.not_covered,
    }))
}

pub(super) fn bath_volumes(s: &mut Session, p: &Value) -> R {
    use crate::bath::{self, Bath, CLASSES, Fixture, KINDS, SUPPLIES, Thing};
    let c = "bath_volumes";
    if !p.is_object() {
        return Err(bad(c, "params must be an object"));
    }
    only(c, p, &["fixture", "things", "public", "standard"])?;
    let public = flag(c, p, "public")?;
    let set = held(s, c, p, ("bath_volumes", "standard"), bath::rule_sets(), |r| r.standard.as_str(), false)?
        .ok_or_else(|| bad(c, "no bathroom volumes in the building codes"))?;
    let f = p.get("fixture").filter(|v| v.is_object()).ok_or_else(|| bad(c, "`fixture` {outline | shower, floor?, rim?} is required"))?;
    let at = |e: String| format!("fixture: {e}");
    only(c, f, &["outline", "shower", "floor", "rim"]).map_err(at)?;
    let fixture = match (f.get("outline").filter(|v| !v.is_null()), point_opt(c, f, "shower").map_err(at)?) {
        (Some(_), None) => {
            let ring = points(c, f, "outline").map_err(at)?;
            if ring.len() < 3 || geom::area(&ring).abs() < 1.0 {
                return Err(bad(c, "fixture: `outline` needs 3 points or more around an area"));
            }
            Fixture::Outline(ring)
        }
        (None, Some(s)) => Fixture::Shower(s),
        _ => return Err(bad(c, "fixture: give `outline` (a tub, tray or recess) or `shower` (a shower with no tray), one of them")),
    };
    let floor = within(c, f, "floor", 0.0, -MAX_COORD, MAX_COORD).map_err(at)?;
    let rim = within(c, f, "rim", 0.0, 0.0, 10_000.0).map_err(at)?;
    let b = Bath { fixture, floor, rim };
    let list = match p.get("things") {
        Some(Value::Array(a)) if !a.is_empty() && a.len() <= 5000 => a,
        _ => return Err(bad(c, "`things` is a list of 1 to 5000 things, each {kind, at: [x, y, z]}")),
    };
    const KEYS: &[&str] = &["name", "kind", "at", "ip", "class", "supply", "voltage", "rcd", "serving"];
    let mut out = Vec::new();
    let mut failing = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let at = |e: String| format!("things[{i}]: {e}");
        let o = item.as_object().ok_or_else(|| bad(c, format!("things[{i}] must be an object")))?;
        if let Some(k) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(bad(c, format!("things[{i}]: unknown parameter `{k}`")));
        }
        let name = string(c, item, "name").map_err(at)?.unwrap_or_else(|| format!("#{}", i + 1));
        if name.chars().count() > MAX_TEXT {
            return Err(bad(c, format!("things[{i}]: `name` is longer than {MAX_TEXT} characters")));
        }
        let kind = choice(c, item, "kind", KINDS, "").map_err(at)?;
        if kind.is_empty() {
            return Err(bad(c, at(format!("`kind` ({}) is required", KINDS.join(", ")))));
        }
        let point = item.get("at").and_then(point3).ok_or_else(|| bad(c, at("`at` [x, y, z] in mm is required".into())))?;
        let ip = match item.get("ip").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(
                v.as_u64().filter(|n| *n <= 8).ok_or_else(|| bad(c, at(format!("`ip` is the IP code's second digit, 0 to 8, got {v}"))))?
                    as u8,
            ),
        };
        let class = choice(c, item, "class", CLASSES, "").map_err(at)?;
        let supply = choice(c, item, "supply", SUPPLIES, "mains").map_err(at)?;
        let optional = |key: &str, hi: f64| -> Result<Option<f64>, String> {
            match item.get(key).filter(|v| !v.is_null()) {
                None => Ok(None),
                Some(_) => within(c, item, key, 0.0, 0.0, hi).map(Some).map_err(at),
            }
        };
        let thing = Thing {
            at: point,
            kind: kind.to_string(),
            ip,
            class: (!class.is_empty()).then(|| class.to_string()),
            supply: supply.to_string(),
            voltage: optional("voltage", 1.0e6)?,
            rcd: optional("rcd", 1.0e6)?,
            serving: flag(c, item, "serving").map_err(at)?,
        };
        let v = set.check(&b, &thing, public);
        let ok = v.allowed && (v.volume.is_none() || v.ip_ok == Some(true));
        if !ok {
            failing.push(name.clone());
        }
        out.push(json!({
            "name": name,
            "kind": kind,
            "volume": v.volume,
            "ip_min": v.ip_min,
            "ip_ok": v.ip_ok,
            "allowed": v.allowed,
            "ok": ok,
            "why": v.why,
            "sources": v.sources,
        }));
    }
    Ok(json!({
        "standard": set.standard,
        "standard_source": set.source,
        "things": out,
        "failing": failing,
        "public": public,
        "not_covered": set.not_covered,
    }))
}

pub(super) fn hydrant_size(s: &mut Session, p: &Value) -> R {
    use crate::hydrant;
    let c = "hydrant_size";
    // The project's rules: its plumbing code's Hydrants (CBPMESP IT 22 in BIMCraft's library).
    let rules = s.model.rules::<hydrant::HydrantRules>();
    let keys: Vec<&str> = rules.types.iter().map(|t| t.key.as_str()).collect();
    let columns = rules.reserve.len().max(1) as f64;
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &["region", "column", "area", "type", "hydrants", "inside", "nominal", "material", "length", "rise"];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    if string(c, p, "region")?.is_some_and(|r| r != "SP") {
        return Err(bad(
            c,
            "`region` must be SP: only IT 22/2025 of the Corpo de Bombeiros of São Paulo is covered, no other state's rule",
        ));
    }
    let round = |x: f64, k: f64| (x * k).round() / k + 0.0;
    let (has_column, has_area) = (!absent(p.get("column")), !absent(p.get("area")));
    let mut system: Option<(u8, f64)> = None;
    if has_column || has_area {
        if !has_column {
            return Err(bad(c, format!("`column` (1 to {columns}, of the code's reserve table) is required with `area`")));
        }
        if !has_area {
            return Err(bad(c, "`area` (m², built) is required with `column`"));
        }
        let column = within(c, p, "column", 1.0, 1.0, columns)?;
        if column.fract() != 0.0 {
            return Err(bad(c, format!("`column` must be a whole number from 1 to {columns}")));
        }
        let area = within(c, p, "area", 0.0, f64::MIN_POSITIVE, 1.0e8)?;
        system = rules.system_for(column as u8, area);
    }
    let mut out = serde_json::Map::new();
    if let Some((t, rti)) = system {
        out.insert("system".into(), json!(t.to_string()));
        out.insert("reserve_m3".into(), json!(rti));
    }
    let key = if absent(p.get("type")) {
        match system {
            Some((4, _)) if !absent(p.get("inside")) => {
                return Err(bad(c, "the system is type 4: give `type` as 4-40 or 4-65, by the nozzle"));
            }
            Some((t, _)) if t != 4 => Some(t.to_string()),
            Some(_) => None,
            None => return Err(bad(c, format!("`type` ({}) or `column` and `area` is required", keys.join(", ")))),
        }
    } else {
        let key = choice(c, p, "type", &keys, "")?;
        if let (Some((t, _)), Some(row)) = (system, rules.kind(key))
            && row.kind != t
        {
            return Err(bad(
                c,
                format!("`type` {key} contradicts `column` {} and `area`, which give type {t}: give one, or make them agree", p["column"]),
            ));
        }
        Some(key.to_string())
    };
    let Some(key) = key else { return Ok(Value::Object(out)) };
    let hydrants = within(c, p, "hydrants", 2.0, 1.0, 1000.0)?;
    if hydrants.fract() != 0.0 {
        return Err(bad(c, "`hydrants` must be a whole number from 1 to 1000"));
    }
    let Some(t) = rules.kind(&key) else { return Err(bad(c, format!("no system type `{key}`"))) };
    let flow = rules.design_flow(&key, hydrants as u32);
    out.insert("type".into(), json!(key));
    out.insert("flow_lpm".into(), json!(flow));
    out.insert("nozzle_head_mca".into(), json!(t.nozzle_head));
    out.insert("hose_dn_mm".into(), json!(t.hose_dn));
    out.insert("hose_length_m".into(), json!(t.hose_length));
    let mut ok = t.nozzle_head <= rules.max_nozzle_head;
    if absent(p.get("inside")) {
        if !absent(p.get("nominal")) {
            return Err(bad(c, "`nominal` needs the pipe's `inside` diameter (mm)"));
        }
        return Ok(Value::Object(out));
    }
    let inside = within(c, p, "inside", 0.0, f64::MIN_POSITIVE, 5000.0)?;
    let materials: Vec<&str> = rules.hazen_c.iter().map(|m| m.material.as_str()).collect();
    let first = if materials.contains(&"steel") { "steel" } else { materials.first().copied().unwrap_or("") };
    let material = choice(c, p, "material", &materials, first)?;
    let cf = rules.hazen_c(material).ok_or_else(|| bad(c, format!("`material` is one of {}", materials.join(", "))))?;
    let length = within(c, p, "length", 0.0, 0.0, MAX_COORD)? / 1000.0;
    let rise = within(c, p, "rise", 0.0, -MAX_COORD, MAX_COORD)? / 1000.0;
    let (v, j) = (hydrant::speed(flow, inside), hydrant::hazen_j(flow, cf, inside));
    let loss = j * length;
    let speed_ok = v <= rules.max_speed + 1e-9;
    ok = ok && speed_ok;
    out.insert("speed_ms".into(), json!(round(v, 100.0)));
    out.insert("speed_ok".into(), json!(speed_ok));
    out.insert("head_loss_m_per_m".into(), json!(round(j, 1.0e5)));
    out.insert("loss_mca".into(), json!(round(loss, 100.0)));
    out.insert("need_mca".into(), json!(round(t.nozzle_head + loss + rise, 100.0)));
    out.insert(
        "need_covers".into(),
        json!("nozzle head + head loss of the straight pipe + rise: not the hose, the fittings or the pressure at the source"),
    );
    if !absent(p.get("nominal")) {
        let nominal = within(c, p, "nominal", 0.0, f64::MIN_POSITIVE, 5000.0)?;
        let size_ok = nominal + 1e-9 >= rules.min_nominal(&key);
        ok = ok && size_ok;
        out.insert("size_ok".into(), json!(size_ok));
    }
    out.insert("ok".into(), json!(ok));
    out.insert(
        "ok_covers".into(),
        json!(format!(
            "nozzle head within {} mca, speed within {} m/s and the pipe's size only: it is not a verdict on the design",
            rules.max_nozzle_head, rules.max_speed
        )),
    );
    Ok(Value::Object(out))
}

pub(super) fn water_size(s: &mut Session, p: &Value) -> R {
    use crate::water::{self, Method};
    let c = "water_size";
    // The project's rules: its plumbing code's Cold Water and Fixtures.
    let rules = s.model.rules::<water::WaterRules>();
    let library = s.model.rules::<crate::plumbing::Fixtures>();
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &["fixtures", "flow", "method", "dn", "length", "fittings", "pressure", "rise"];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let whole = |key: &str, kind: &str, n: &Value| {
        n.as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 10_000.0 && n.fract() == 0.0)
            .ok_or_else(|| bad(c, format!("`{key}`: `{kind}` must be a whole number from 0 to 10000, got {n}")))
    };
    let said = choice(c, p, "method", &["weights", "sum"], "weights")?;
    let method = Method::parse(if absent(p.get("method")) { rules.flow_method.as_str() } else { said }).unwrap_or(Method::Weights);
    let flow = match (absent(p.get("flow")), p.get("fixtures")) {
        (false, f) if !absent(f) => return Err(bad(c, "give `flow` or `fixtures`, not both")),
        (false, _) => within(c, p, "flow", 0.0, f64::MIN_POSITIVE, 1000.0)?,
        (true, Some(Value::Object(f))) => {
            let mut list: Vec<(&str, f64)> = Vec::new();
            for (kind, n) in f {
                if library.fixture(kind).is_none() {
                    return Err(bad(c, format!("`fixtures`: no fixture `{kind}`, use {}", library.kinds().join(", "))));
                }
                let n = whole("fixtures", kind, n)?;
                list.push((kind.as_str(), n));
            }
            rules.design_flow(method, &list, &library)
        }
        (true, Some(v)) if !absent(Some(v)) => return Err(bad(c, format!("`fixtures` must be an object {{kind: count}}, got {v}"))),
        _ => 0.0,
    };
    if flow <= 0.0 {
        return Err(bad(c, "`flow` (L/s) or `fixtures` is required"));
    }
    let dn = if absent(p.get("dn")) {
        rules.smallest_dn(flow).ok_or_else(|| {
            let dns = rules.dns();
            let (first, last) = (dns.first().copied().unwrap_or(0.0), dns.last().copied().unwrap_or(0.0));
            bad(c, format!("no DN of the code's pipes ({first} to {last}) keeps the speed within {} m/s at that flow", rules.max_speed))
        })?
    } else {
        let dn = within(c, p, "dn", 0.0, 0.0, 1000.0)?;
        rules.inside(dn).map(|_| dn).ok_or_else(|| {
            let dns: Vec<String> = rules.dns().iter().map(|d| d.to_string()).collect();
            bad(c, format!("`dn` must be one of {} (the code's pipes)", dns.join(", ")))
        })?
    };
    let inside = rules.inside(dn).ok_or_else(|| bad(c, "`dn` is not one of the code's pipes"))?;
    let mut length = within(c, p, "length", 0.0, 0.0, MAX_COORD)? / 1000.0;
    match p.get("fittings") {
        v if absent(v) => {}
        Some(Value::Object(f)) => {
            for (kind, n) in f {
                let le = rules
                    .equivalent_length(dn, kind)
                    .ok_or_else(|| bad(c, format!("`fittings`: no fitting `{kind}`, use {}", rules.fittings.join(", "))))?;
                length += le * whole("fittings", kind, n)?;
            }
        }
        Some(v) => return Err(bad(c, format!("`fittings` must be an object {{fitting: count}}, got {v}"))),
        None => {}
    }
    let (speed, j) = water::head_loss(flow, inside, rules.roughness);
    let loss = j * length * water::KPA_PER_M;
    let round = |x: f64, k: f64| (x * k).round() / k + 0.0;
    let mut ok = speed <= rules.max_speed + 1e-9;
    let end = if absent(p.get("pressure")) {
        None
    } else {
        let pressure = within(c, p, "pressure", 0.0, 0.0, 1.0e5)?;
        let rise = within(c, p, "rise", 0.0, -MAX_COORD, MAX_COORD)? / 1000.0;
        let end = pressure - loss - rise * water::KPA_PER_M;
        ok = ok && end >= rules.min_use_kpa;
        Some(end)
    };
    Ok(json!({
        "flow_lps": round(flow, 1000.0),
        "dn": dn,
        "inside_mm": round(inside, 10.0),
        "speed_ms": round(speed, 100.0),
        "head_loss_m_per_m": round(j, 1.0e5),
        "equivalent_length_m": round(length, 100.0),
        "loss_kpa": round(loss, 100.0),
        "end_kpa": end.map(|e| round(e, 100.0)),
        "ok": ok,
        "ok_covers": if end.is_some() { "the speed and the pressure left at the end" } else { "the speed alone: no pressure was given" },
    }))
}

pub(super) fn reservoir_size(s: &mut Session, p: &Value) -> R {
    use crate::reservoir::{self, Input, Kind, Status};
    let c = "reservoir_size";
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &[
        "daily_l",
        "people",
        "per_person_l",
        "days",
        "fire_l",
        "house",
        "lower_percent",
        "compartments",
        "fill_flow",
        "pumps",
        "towers",
        "smallest_l",
        "peak_l",
    ];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let whole = |key: &str, lo: f64, hi: f64| -> Result<Option<u32>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite() && *n >= lo && *n <= hi && n.fract() == 0.0)
                .map(|n| Some(n as u32))
                .ok_or_else(|| bad(c, format!("`{key}` must be a whole number from {lo} to {hi}, got {v}"))),
            None => Ok(None),
        }
    };
    let optional = |key: &str, hi: f64| -> Result<Option<f64>, String> {
        if absent(p.get(key)) { Ok(None) } else { within(c, p, key, 0.0, f64::MIN_POSITIVE, hi).map(Some) }
    };
    let people = whole("people", 1.0, 1.0e6)?;
    let per_person = optional("per_person_l", 10_000.0)?;
    let (daily_l, source) = match (optional("daily_l", 1.0e9)?, people, per_person) {
        (Some(_), Some(_), _) => return Err(bad(c, "`people` and `daily_l` are two ways to give the consumption: give one")),
        (Some(_), None, Some(_)) => return Err(bad(c, "`per_person_l` goes with `people`, not with `daily_l`")),
        (Some(d), None, None) => (d, "given as `daily_l`"),
        (None, Some(n), Some(l)) => (f64::from(n) * l, "`people` times `per_person_l`"),
        (None, Some(_), None) => {
            return Err(bad(c, "`people` needs `per_person_l` (litres per person per day): the standard gives none, so it is yours"));
        }
        (None, None, Some(_)) => return Err(bad(c, "`per_person_l` needs `people`")),
        (None, None, None) => return Err(bad(c, "`daily_l` (litres a day), or `people` and `per_person_l`, is required")),
    };
    let days = within(c, p, "days", 1.0, 0.01, 365.0)?;
    let fire_l = within(c, p, "fire_l", 0.0, 0.0, 1.0e9)?;
    let lower_percent = if absent(p.get("lower_percent")) { None } else { Some(within(c, p, "lower_percent", 0.0, 0.0, 100.0)?) };
    let input = Input {
        daily_l,
        days,
        fire_l,
        house: flag(c, p, "house")?,
        lower_percent,
        compartments: whole("compartments", 0.0, 1000.0)?,
        fill_flow_lps: optional("fill_flow", 1.0e6)?,
        pumps: whole("pumps", 0.0, 1000.0)?,
        towers: whole("towers", 1.0, 1000.0)?.unwrap_or(1),
        smallest_l: optional("smallest_l", 1.0e9)?,
        peak_l: optional("peak_l", 1.0e9)?,
    };
    let r = reservoir::size_by(&input, &s.model.rules::<reservoir::ReservoirRules>());
    let round = |x: f64, k: f64| (x * k).round() / k + 0.0;
    let pending: Vec<&str> = r.checks.iter().filter(|k| k.status == Status::Pending).map(|k| k.id).collect();
    Ok(json!({
        "daily_consumption_l": round(daily_l, 100.0),
        "consumption": {
            "source": source,
            "kind": Kind::Assumption.name(),
            "note": "the standard gives no litres per person per day: the value is the project's, from a source it names",
        },
        "potable_volume_l": round(r.potable_l, 100.0),
        "fire_reserve_l": round(fire_l, 100.0),
        "total_volume_l": round(r.total_l, 100.0),
        "calc": [
            {"what": "potable volume", "formula": "days x daily consumption", "value": round(r.potable_l, 100.0), "unit": "L"},
            {"what": "total volume", "formula": "potable volume + fire reserve", "value": round(r.total_l, 100.0), "unit": "L"},
            {"what": "least supply flow", "formula": "daily consumption / (refill hours x 3600)", "value": round(r.min_fill_flow_lps, 1000.0), "unit": "L/s"},
        ],
        "refill": {"hours": r.refill_hours, "min_flow_lps": round(r.min_fill_flow_lps, 1000.0)},
        "split": r.split.map(|s| json!({
            "kind": Kind::Assumption.name(),
            "lower_percent": s.lower_percent,
            "lower_l": round(s.lower_l, 100.0),
            "upper_l": round(s.upper_l, 100.0),
            "note": "the standard fixes no share between the lower and the upper reservoir: this is the project's",
        })),
        "suggested_split": {
            "kind": Kind::Practice.name(),
            "lower_percent": r.suggested_lower_percent,
            "note": "the usual share, a common practice and not a requirement; give `lower_percent` to choose",
        },
        "checks": r.checks.iter().map(|k| json!({
            "id": k.id,
            "kind": k.kind.name(),
            "status": k.status.name(),
            "text": k.text,
            "source": k.source,
        })).collect::<Vec<_>>(),
        "pending": pending,
        "ok": r.checks.iter().all(|k| k.status != Status::Fail),
        "ok_covers": "the checks that could be made: none failed; `pending` lists what an input not given left open",
        "not_covered": "the pump's head and power, the recalque pipe (Forchheimer is not the standard's and is not offered here), the fire reserve's own rules and the consumption per person",
    }))
}

pub(super) fn storm_size(s: &mut Session, p: &Value) -> R {
    use crate::storm::{self, Off, Outlet};
    let c = "storm_size";
    // The project's rules: its plumbing code's Storm Drainage, and the rain of its Site and Climate.
    let rules = s.model.rules::<storm::StormRules>();
    let site_rain = s.model.codes.site.rain_intensity.filter(|r| *r > 0.0);
    let o = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    const KEYS: &[&str] = &["kind", "area", "rainfall", "flow", "outlet", "gutter", "length", "slope", "inside", "material"];
    if let Some(key) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let kind = choice(c, p, "kind", &["downpipe", "horizontal"], "")?;
    if kind.is_empty() {
        return Err(bad(c, "`kind` (downpipe or horizontal) is required"));
    }
    let mine: &[&str] = if kind == "downpipe" { &["outlet", "gutter", "length"] } else { &["slope", "inside", "material"] };
    if let Some(key) =
        ["outlet", "gutter", "length", "slope", "inside", "material"].into_iter().find(|k| o.contains_key(*k) && !mine.contains(k))
    {
        return Err(bad(c, format!("`{key}` does not apply to a {kind}")));
    }
    if !absent(p.get("flow"))
        && let Some(key) = ["area", "rainfall"].into_iter().find(|k| o.contains_key(*k))
    {
        return Err(bad(c, format!("`{key}` and `flow` are two ways to give the flow: give one")));
    }
    let outlet = Outlet::parse(choice(c, p, "outlet", &["edge", "funnel"], "edge")?).unwrap_or(Outlet::Edge);
    // Where the rainfall comes from: given, the project's site, or the code's default for a small roof.
    let mut rain_from = "given";
    let flow = if absent(p.get("flow")) {
        let area = within(c, p, "area", 0.0, 0.0, 1.0e7)?;
        if area <= 0.0 {
            return Err(bad(c, "`area` (m², the roof that drains) or `flow` (L/min) is required"));
        }
        let rain = if !absent(p.get("rainfall")) {
            within(c, p, "rainfall", rules.default_rain, f64::MIN_POSITIVE, 1000.0)?
        } else if let Some(r) = site_rain {
            rain_from = "site";
            r
        } else if area > rules.default_rain_max_area {
            return Err(bad(
                c,
                format!(
                    "`rainfall` (mm/h, from the standard's table for the place and return period) is required above {} m², or the project's Site and Climate (`site_climate`): the default {} mm/h is for smaller roofs",
                    rules.default_rain_max_area, rules.default_rain
                ),
            ));
        } else {
            rain_from = "default";
            rules.default_rain
        };
        storm::design_flow(rain, area)
    } else {
        rain_from = "flow";
        within(c, p, "flow", 0.0, f64::MIN_POSITIVE, 1.0e9)?
    };
    let round = |x: f64, k: f64| (x * k).round() / k + 0.0;
    if kind == "downpipe" {
        if absent(p.get("gutter")) {
            let [lo, hi] = rules.depth_range;
            return Err(bad(c, format!("`gutter` (the water depth in the gutter, {lo} to {hi} mm) is required")));
        }
        if absent(p.get("length")) {
            return Err(bad(c, "`length` (the downpipe's, mm) is required"));
        }
        let (gutter, length) = (within(c, p, "gutter", 0.0, 0.0, 10_000.0)?, within(c, p, "length", 0.0, 0.0, MAX_COORD)? / 1000.0);
        let d = storm::downpipe_by(&rules, outlet, flow, gutter, length).map_err(|off| {
            let ([lo, hi], [_, most]) = (rules.depth_range, rules.diameter_axis);
            bad(
                c,
                match off {
                    Off::Depth => format!("the water depth in the gutter must be {lo} to {hi} mm: the abacuses stop there"),
                    Off::Length => format!("a downpipe shorter than {} m is off the abacuses", rules.min_length),
                    Off::Diameter => format!("more than {most} mm inside is off the code's downpipe abacuses"),
                },
            )
        })?;
        return Ok(
            json!({"flow_lpm": round(flow, 100.0), "inside_mm": round(d.diameter, 10.0), "by_depth_mm": round(d.by_depth, 10.0), "by_length_mm": round(d.by_length, 10.0), "rainfall_from": rain_from}),
        );
    }
    if absent(p.get("slope")) {
        return Err(bad(c, format!("`slope` (a fraction, {} at least) is required", rules.min_slope)));
    }
    let slope = within(c, p, "slope", 0.0, 0.0, 1.0)?;
    if slope + 1e-9 < rules.min_slope {
        return Err(bad(c, format!("`slope` must be {} % ({}) at least, the code's least", rules.min_slope * 100.0, rules.min_slope)));
    }
    let materials: Vec<&str> = rules.roughness.iter().map(|r| r.material.as_str()).collect();
    let material = string(c, p, "material")?.unwrap_or_else(|| materials.first().map_or_else(String::new, |m| m.to_string()));
    let n = rules.n(&material).ok_or_else(|| bad(c, format!("`material` is one of {}", materials.join(", "))))?;
    let need = storm::horizontal_diameter(flow, slope, n);
    let inside = within(c, p, "inside", 0.0, 0.0, 10_000.0)?;
    let carries = (inside > 0.0).then(|| storm::manning_flow(inside, slope, n));
    Ok(json!({
        "flow_lpm": round(flow, 100.0),
        "inside_mm": round(need, 10.0),
        "carries_lpm": carries.map(|q| round(q, 10.0)),
        "ok": carries.map(|q| q + 1e-9 >= flow),
        "rainfall_from": rain_from,
    }))
}

pub(super) fn undo(s: &mut Session, p: &Value) -> R {
    let count = steps("undo", p)?;
    match s.author.clone() {
        Some(by) => s.undo_own(&by, false, count),
        None => s.step_back(false, count),
    }
}

pub(super) fn redo(s: &mut Session, p: &Value) -> R {
    let count = steps("redo", p)?;
    match s.author.clone() {
        Some(by) => s.undo_own(&by, true, count),
        None => s.step_back(true, count),
    }
}

/// How many steps undo or redo takes: `count`, 1 by default.
pub(super) fn steps(c: &str, p: &Value) -> Result<usize, String> {
    if let Some(key) = p.as_object().and_then(|o| o.keys().find(|k| k.as_str() != "count")) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    count_opt(c, p, "count", 1)
}

// ---------- modelling ----------

pub(super) fn highrise(s: &mut Session, p: &Value) -> R {
    let params = p.as_object().ok_or_else(|| bad("highrise", "params must be an object"))?;
    if let Some(key) = params.keys().find(|k| k.as_str() != "storeys") {
        return Err(bad("highrise", format!("unknown parameter `{key}`")));
    }
    let storeys = count_opt("highrise", p, "storeys", 20)?;
    if !(1..=80).contains(&storeys) {
        return Err(bad("highrise", "`storeys` must be between 1 and 80"));
    }
    let model = crate::sample::highrise(storeys as u32)?;
    let elements = model.elements.len();
    s.reset(model, None);
    Ok(json!({"storeys": storeys, "elements": elements}))
}

pub(super) fn tower(s: &mut Session, p: &Value) -> R {
    let c = "tower";
    let params = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    if let Some(key) = params.keys().find(|k| !["storeys", "plate", "annotation", "sheets"].contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let plate = match p.get("plate") {
        v if absent(v) => crate::sample::tower::Plate::REFERENCE,
        Some(Value::String(s)) if s == "reference" => crate::sample::tower::Plate::REFERENCE,
        Some(Value::String(s)) if s == "small" => crate::sample::tower::Plate::SMALL,
        _ => return Err(bad(c, "`plate` must be `reference` or `small`")),
    };
    let max = crate::sample::tower::MAX_STOREYS;
    let storeys = count_opt(c, p, "storeys", max as usize)?;
    let storeys = u32::try_from(storeys)
        .ok()
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| bad(c, format!("`storeys` must be between 1 and {max}")))?;
    let drawings = crate::sample::tower::Drawings { annotation: flag(c, p, "annotation")?, sheets: flag(c, p, "sheets")? };
    let model = crate::sample::tower::drawn(plate, storeys, drawings)?;
    let elements = model.elements.len();
    s.reset(model, None);
    Ok(json!({"storeys": storeys, "elements": elements}))
}

pub(super) fn level(s: &mut Session, p: &Value) -> R {
    let c = "level";
    let elevation = num(c, p, "elevation")?.ok_or_else(|| bad(c, "`elevation` in mm is required"))?;
    let m = &s.model;
    let taken: BTreeSet<&str> = m.levels().into_iter().map(|(_, l)| l.name.as_str()).collect();
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let level = m.language.word("Level");
            (taken.len() + 1..).map(|n| format!("{level} {n}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let extent = match p.get("extent") {
        v if absent(v) => None,
        _ => match points(c, p, "extent")?.as_slice() {
            [a, b] => Some([*a, *b]),
            _ => return Err(bad(c, "`extent` is two corners, [[x, y], [x, y]]: south-west, then north-east")),
        },
    };
    let elevation_base = origin_param(c, p)?;
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.level_types.contains_key(&t) => Some(t),
        Some(t) => return Err(bad(c, format!("there's no level type `{t}`; `level_type` lists them"))),
        None if m.adopt_dimension_types => m.adopted_level_type_name(),
        None => None,
    };
    let level = Level { extent, elevation_base, type_name, ..Level::new(name.clone(), elevation) };
    let text = m.level_elevation_text(&level);
    let heading_text = m.level_heading_text(&level);
    let type_name = level.type_name.clone().or_else(|| crate::elevation_types::default_level_type(&m.level_types).cloned());
    let id = s.model_mut().insert(Element::Level(level));
    Ok(json!({"id": id, "name": name, "type": type_name, "elevation_text": text, "heading_text": heading_text}))
}

/// A scan brought in from a file, or one the project holds, placed: its middle on `at` and its foot on the level, or where the
/// file's coordinates put it.
pub(super) fn point_cloud(s: &mut Session, p: &Value) -> R {
    let c = "point_cloud";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let paths: Option<Vec<PathBuf>> = match p.get("path") {
        None | Some(Value::Null) => None,
        Some(Value::String(one)) => Some(vec![PathBuf::from(one)]),
        Some(Value::Array(all)) if all.is_empty() => {
            return Err(bad(c, "`path` is a scan file, or a list of the files of one scan's stations, not an empty list"));
        }
        Some(Value::Array(all)) if all.len() > cloud::MAX_STATIONS => {
            return Err(bad(c, format!("a scan comes from up to {} files, not {}", cloud::MAX_STATIONS, all.len())));
        }
        Some(Value::Array(all)) => Some(
            all.iter()
                .map(|v| v.as_str().map(PathBuf::from).ok_or_else(|| bad(c, format!("`path` lists files by their paths, not {v}"))))
                .collect::<Result<_, _>>()?,
        ),
        Some(v) => return Err(bad(c, format!("`path` is a scan file, or a list of the files of one scan's stations, not {v}"))),
    };
    let (name, scan, new) = match (paths, string(c, p, "cloud")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path`, a scan file to bring in, or `cloud`, a scan the project holds; not both")),
        (None, None) => {
            return Err(bad(
                c,
                "give `path`, a scan file (PTS, XYZ, PLY, LAS or E57) to bring in, or `cloud`, the name of a scan the project holds",
            ));
        }
        (None, Some(n)) => {
            let scan = m.clouds.get(&n).cloned().ok_or_else(|| {
                let names: Vec<&str> = m.clouds.keys().map(String::as_str).collect();
                bad(
                    c,
                    format!(
                        "the project holds no scan named `{n}` (it holds: {})",
                        if names.is_empty() { "none".into() } else { names.join(", ") }
                    ),
                )
            })?;
            (n, scan, false)
        }
        (Some(paths), None) => {
            let mut formats = Vec::with_capacity(paths.len());
            for path in &paths {
                let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                formats.push(cloud::Format::from_extension(&ext).map_err(|e| bad(c, format!("{}: {e}", path.display())))?);
            }
            let stem = paths
                .first()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "scan".into(), |s| s.to_string_lossy().chars().take(MAX_TEXT).collect());
            let name = string(c, p, "name")?.unwrap_or(stem);
            if name.trim().is_empty() {
                return Err(bad(c, "a scan needs a `name`"));
            }
            if m.clouds.contains_key(&name) {
                return Err(bad(
                    c,
                    format!(
                        "the project already holds a scan named `{name}`: place it again with `cloud`, or bring this file in under another `name`"
                    ),
                ));
            }
            if m.clouds.len() >= cloud::MAX_CLOUDS {
                return Err(bad(c, format!("the project holds {} scans already; delete the point clouds of one first", cloud::MAX_CLOUDS)));
            }
            let scale = match string(c, p, "units")? {
                None => 1000.0,
                Some(u) => cloud::unit(&u).ok_or_else(|| bad(c, format!("`units` is one of mm, cm, m, in, ft, not {u}")))?,
            };
            let spacing = num(c, p, "spacing")?.unwrap_or(0.0);
            // What the project's other scans leave of what it may hold, shared among the files.
            let held: usize = m.clouds.values().map(Cloud::len).sum();
            let cap = cloud::MAX_CLOUD_POINTS.saturating_sub(held);
            if cap == 0 {
                return Err(bad(c, format!("the project's scans hold {held} points, all it may; delete the point clouds of one first")));
            }
            let options = cloud::Options { scale, spacing, cap: (cap / paths.len()).max(1) };
            let mut scans = Vec::with_capacity(paths.len());
            for (path, format) in paths.iter().zip(formats) {
                let len = std::fs::metadata(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
                if len > cloud::MAX_BYTES as u64 {
                    return Err(bad(c, format!("{} is too large ({len} bytes; up to {})", path.display(), cloud::MAX_BYTES)));
                }
                let bytes = std::fs::read(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
                let read = cloud::read(&bytes, format, &options).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
                let source = path.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                scans.push((source, read));
            }
            let scan = match <[_; 1]>::try_from(scans) {
                Ok([(source, read)]) => Cloud::new(&source, read),
                Err(scans) => cloud::merge(scans, spacing).and_then(|(read, stations)| Cloud::of_stations(read, stations)),
            };
            (name, scan.map_err(|e| bad(c, e))?, true)
        }
    };
    let (lo, _) = scan.bounds();
    let origin = scan.origin();
    let mut site = m.site().clone();
    let mut acquired = None;
    let mut angle = 0.0;
    let (mut at, mut offset) = match string(c, p, "origin")?.as_deref() {
        None | Some("centre" | "center") => (P2(0.0, 0.0), -lo[2]),
        Some("shared") => {
            // Its file's coordinates are the map's: its middle goes where the active location puts it, turned to match.
            if flag(c, p, "acquire")? {
                site.acquire([origin[0], origin[1], origin[2] + lo[2]]);
                site.check().map_err(|e| bad(c, e))?;
                acquired = Some(site.location(m.coordinates.survey));
            }
            let here = site.to_internal(origin);
            if !here.iter().all(|x| x.abs() <= MAX_COORD) {
                return Err(bad(c, far_message(here)));
            }
            angle = -site.rotation;
            (P2(here[0], here[1]), here[2] - m.elevation(level))
        }
        Some("file") => {
            let z = origin[2] - m.elevation(level);
            if !(origin[0].abs() <= MAX_COORD && origin[1].abs() <= MAX_COORD && z.abs() <= MAX_COORD) {
                return Err(bad(
                    c,
                    format!(
                        "the scan's middle lies at {origin:?} mm in its file, past the {MAX_COORD} mm a model reaches: place it by its `centre`"
                    ),
                ));
            }
            (P2(origin[0], origin[1]), z)
        }
        Some(o) => {
            return Err(bad(
                c,
                format!(
                    "`origin` is centre (its middle on `at`, its foot on the level), file (where its file puts it) or shared (where \
                     its coordinates, the map's, put it by the active location), not {o}"
                ),
            ));
        }
    };
    if let Some(a) = point_opt(c, p, "at")? {
        at = a;
    }
    if let Some(o) = num(c, p, "offset")? {
        offset = o;
    }
    if let Some(a) = num(c, p, "angle")? {
        angle = a;
    }
    let (points, read) = (scan.len(), scan.read());
    let m = s.model_mut();
    if new {
        m.clouds.insert(name.clone(), scan);
    }
    if acquired.is_some() {
        m.set_site(site);
    }
    let id = m.insert(Element::PointCloud(PointCloud { cloud: name.clone(), level, at, offset, angle }));
    Ok(json!({"id": id, "cloud": name, "points": points, "read": read, "origin": origin, "acquired": acquired}))
}

// ---------- CAD drawings ----------

/// The file `path` names, a relative one beside the project's file: where a link or a linked drawing is read from.
pub(super) fn beside(s: &Session, path: &str) -> PathBuf {
    let at = PathBuf::from(path);
    match (&s.path, at.is_relative()) {
        (Some(project), true) => project.parent().map_or(at.clone(), |dir| dir.join(&at)),
        _ => at,
    }
}

/// The bytes of the DXF file `path` (a DWG's, read by the session's DWG reader, as the DXF it becomes) and notes on what a
/// DWG's read left out, or why it can't be brought in.
pub(super) fn read_dxf_file(s: &Session, path: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let full = beside(s, path);
    match ext(&full).as_str() {
        "dxf" => {}
        "dwg" => {
            let Some(read) = &s.dwg else {
                return Err(format!(
                    "{}: this BIMCraft has no DWG reader built in; save it as DXF (any version, ASCII) from the program that \
                     made it, or convert it with a DWG to DXF converter, and bring that in",
                    full.display()
                ));
            };
            return read(&full).map_err(|e| format!("{}: {e}", full.display()));
        }
        other => return Err(format!("{}: a .{other} file isn't a CAD drawing BIMCraft reads; it reads DXF", full.display())),
    }
    let len = std::fs::metadata(&full).map_err(|e| format!("{}: {e}", full.display()))?.len();
    if len > crate::dxf::MAX_BYTES as u64 {
        return Err(format!("{} is too large ({len} bytes; up to {})", full.display(), crate::dxf::MAX_BYTES));
    }
    std::fs::read(&full).map(|bytes| (bytes, Vec::new())).map_err(|e| format!("{}: {e}", full.display()))
}

/// The CAD import `id` names, by id or GUID.
pub(super) fn cad_import<'m>(c: &str, m: &'m Model, p: &Value) -> Result<(Id, &'m CadImport), String> {
    let v = p.get("id").filter(|v| !v.is_null()).ok_or_else(|| bad(c, "`id`, a CAD import's id or GUID, is required"))?;
    let id = element_id(c, m, v)?;
    match m.elements.get(id) {
        Some(Element::CadImport(ci)) => Ok((id, ci)),
        Some(e) => Err(bad(c, format!("{} {id} isn't a CAD import", e.category()))),
        None => Err(bad(c, format!("no element {id}"))),
    }
}

/// `key`, a list of a drawing's layer names, each one it has.
pub(super) fn layer_list(c: &str, p: &Value, key: &str, cad: &Cad) -> Result<Vec<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= crate::model::MAX_HIDDEN => a
            .iter()
            .map(|v| {
                let n = v.as_str().ok_or_else(|| bad(c, format!("`{key}` lists layers by name, not {v}")))?;
                if cad.dxf().layer(n).is_none() {
                    let names: Vec<&str> = cad.dxf().layers.iter().take(20).map(|l| l.name.as_str()).collect();
                    let more = if cad.dxf().layers.len() > 20 { "…" } else { "" };
                    return Err(bad(c, format!("the drawing has no layer `{n}` (it has: {}{more})", names.join(", "))));
                }
                Ok(n.to_string())
            })
            .collect(),
        Some(v) => Err(bad(c, format!("`{key}` is a list of layer names, of up to {}, not {v}", crate::model::MAX_HIDDEN))),
        None => Ok(Vec::new()),
    }
}

/// A drawing's layers as a reply lists them: each with its colour, its linetype, and whether it shows.
pub(super) fn layers_json(cad: &Cad, hidden: &BTreeSet<String>, in_view: Option<&BTreeSet<String>>) -> Value {
    let rows: Vec<Value> = cad
        .dxf()
        .layers
        .iter()
        .map(|l| {
            let color = l.color.rgb().map(|c| json!([c.0, c.1, c.2]));
            let mut row = json!({"name": l.name, "color": color, "linetype": l.linetype, "shown": !hidden.contains(&l.name)});
            if let Some(v) = in_view {
                row["shown_in_view"] = json!(!hidden.contains(&l.name) && !v.contains(&l.name));
            }
            row
        })
        .collect();
    json!(rows)
}

/// The layers a drawing's file has off or frozen: those an import of only its visible layers hides.
pub(super) fn off_layers(cad: &Cad) -> BTreeSet<String> {
    cad.dxf().layers.iter().filter(|l| l.off || l.frozen).map(|l| l.name.clone()).collect()
}

/// A DXF drawing brought in, or one the project holds placed again, as an element: Revit's Import CAD (and Link CAD).
/// The 3D model at `path` read as `import_mesh` reads it, an OBJ in `units` with `up` its file's up axis.
pub(super) fn read_mesh(c: &str, path: &Path, units: Option<&str>, up: Option<&str>) -> Result<crate::mesh_in::Read, String> {
    let format = ext(path);
    let beside = |name: &str| -> Option<Vec<u8>> {
        // Only a file beside it or under it: a name that climbs out (`..`) or is absolute is not read.
        let rel = Path::new(name);
        let ok = rel.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
        let dir = path.parent()?;
        if !ok {
            return None;
        }
        let f = dir.join(rel);
        (std::fs::metadata(&f).ok()?.len() <= crate::mesh_in::MAX_BYTES as u64).then(|| std::fs::read(f).ok()).flatten()
    };
    let size = std::fs::metadata(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
    if size > crate::mesh_in::MAX_BYTES as u64 {
        return Err(bad(c, format!("{} is larger than {} MB", path.display(), crate::mesh_in::MAX_BYTES >> 20)));
    }
    let bytes = std::fs::read(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    match format.as_str() {
        "obj" => {
            let mm = match units {
                None => 1000.0,
                Some(u) => crate::cloud::unit(u).ok_or_else(|| bad(c, format!("`units` is one of mm, cm, m, in, ft, not {u}")))?,
            };
            let up_is_y = match up {
                None | Some("y") => true,
                Some("z") => false,
                Some(other) => return Err(bad(c, format!("`up` is y or z, not {other}"))),
            };
            let text = String::from_utf8_lossy(&bytes);
            crate::mesh_in::obj(&text, mm, up_is_y, |lib| beside(lib).map(|b| String::from_utf8_lossy(&b).into_owned()))
        }
        "gltf" | "glb" => {
            if units.is_some() || up.is_some() {
                return Err(bad(c, "a glTF is in metres with y up, as its specification says: give no `units` or `up`"));
            }
            crate::mesh_in::gltf(&bytes, beside)
        }
        other => return Err(bad(c, format!("bring in an .obj, .gltf or .glb, not `.{other}`"))),
    }
    .map_err(|e| bad(c, format!("{}: {e}", path.display())))
}

/// Where object `o` of a 3D model stands: the middle of its base, mm, rounded to a thousandth.
pub(super) fn mesh_origin(o: &crate::mesh_in::Object) -> [f64; 3] {
    let pts = o.parts.iter().flat_map(|p| p.tris.iter().flatten());
    let (lo, hi) = pts.fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), q| {
        ([lo[0].min(q[0]), lo[1].min(q[1]), lo[2].min(q[2])], [hi[0].max(q[0]), hi[1].max(q[1]), hi[2].max(q[2])])
    });
    [((lo[0] + hi[0]) / 2.0 * 1e3).round() / 1e3, ((lo[1] + hi[1]) / 2.0 * 1e3).round() / 1e3, (lo[2] * 1e3).round() / 1e3]
}

/// The forms of object `o` about `origin`, a form for each of its materials; the colours the file gives them in `colours`.
pub(super) fn mesh_forms(
    o: &crate::mesh_in::Object,
    origin: [f64; 3],
    colours: &mut BTreeMap<String, [u8; 4]>,
) -> Vec<crate::family::Form> {
    o.parts
        .iter()
        .map(|part| {
            let material = if part.material.name == "Default" { String::new() } else { part.material.name.clone() };
            if let (false, Some(rgba)) = (material.is_empty(), part.material.rgba) {
                colours.entry(material.clone()).or_insert(rgba);
            }
            let local = |q: &[f64; 3]| [q[0] - origin[0], q[1] - origin[1], q[2] - origin[2]].map(|v| (v * 1e3).round() / 1e3 + 0.0);
            let mesh: Vec<[[f64; 3]; 3]> = part.tris.iter().map(|t| [local(&t[0]), local(&t[1]), local(&t[2])]).collect();
            crate::family::Form { mesh: Arc::new(mesh), material, ..crate::family::Form::default() }
        })
        .collect()
}

/// The materials a 3D model named that the project hadn't (`known`), coloured as the file says.
pub(super) fn mesh_colours(m: &mut Model, known: &std::collections::HashSet<String>, colours: BTreeMap<String, [u8; 4]>) {
    m.adopt_materials();
    for (name, [r, g, b, a]) in colours.into_iter().filter(|(n, _)| !known.contains(n)) {
        if let Some(x) = m.materials.get_mut(&name) {
            x.color = [r, g, b];
            x.transparency = (100 - u16::from(a) * 100 / 255) as u8;
        }
    }
}

pub(super) fn import_mesh(s: &mut Session, p: &Value) -> R {
    use crate::family::{Category, Family, MAX_FORMS};
    let c = "import_mesh";
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required: an .obj, .gltf or .glb file"))?);
    let level = level_param(c, &s.model, p, "level")?;
    let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let (units, up) =
        if absent(p.get("units")) && absent(p.get("up")) { (None, None) } else { (string(c, p, "units")?, string(c, p, "up")?) };
    let read = read_mesh(c, &path, units.as_deref(), up.as_deref())?;
    // Where it is kept, so Manage Links finds it whatever folder the project is later opened from.
    let kept = std::path::absolute(&path).unwrap_or_else(|_| path.clone()).to_string_lossy().into_owned();
    let mut left_out: BTreeMap<String, usize> = read.left_out.clone();
    if read.objects.is_empty() {
        let why = if left_out.is_empty() { String::new() } else { format!(" (left out: {left_out:?})") };
        return Err(bad(c, format!("{} has no triangles to bring in{why}", path.display())));
    }
    let m = Arc::make_mut(&mut s.model);
    let known: std::collections::HashSet<String> = m.materials.keys().cloned().collect();
    let mut colours: BTreeMap<String, [u8; 4]> = BTreeMap::new();
    let (mut families, mut components) = (Vec::new(), Vec::new());
    for o in read.objects {
        // The family stands on its base, its middle on its origin; the component puts it back where the file has it.
        let origin = mesh_origin(&o);
        if o.parts.len() > MAX_FORMS {
            *left_out.entry(format!("objects of more than {MAX_FORMS} materials")).or_default() += 1;
            continue;
        }
        let forms = mesh_forms(&o, origin, &mut colours);
        let stem = if o.name.trim().is_empty() { "Imported".to_string() } else { o.name.clone() };
        let name = (1..=1000)
            .map(|n| if n == 1 { stem.clone() } else { format!("{} ({n})", stem.chars().take(MAX_TEXT - 8).collect::<String>()) })
            .find(|n| !m.families.contains_key(n))
            .ok_or_else(|| bad(c, format!("the project has too many families named `{stem}`")))?;
        let source = crate::mesh_in::Source { path: kept.clone(), object: o.name.clone(), origin, units: units.clone(), up: up.clone() };
        let mut family = Family { category: Category::Generic, forms, source: Some(source), ..Family::default() };
        family.types.insert("Imported".into(), BTreeMap::new());
        if let Err(why) = family.check(&|_| true) {
            *left_out.entry(format!("objects whose family can't be made ({why})")).or_default() += 1;
            continue;
        }
        m.families.insert(name.clone(), family);
        let id = m.insert(Element::Component(Component {
            tilt: None,
            adaptive: None,
            family: name.clone(),
            type_name: "Imported".into(),
            level,
            at: P2(at.0 + origin[0], at.1 + origin[1]),
            angle: 0.0,
            offset: origin[2],
            mirrored: false,
            params: BTreeMap::new(),
            host: None,
            panel: None,
        }));
        families.push(name);
        components.push(id);
    }
    if components.is_empty() {
        return Err(bad(c, format!("nothing of {} could come in: {left_out:?}", path.display())));
    }
    mesh_colours(m, &known, colours);
    Ok(json!({"components": components, "families": families, "left_out": left_out}))
}

/// Reload a 3D model, as Manage Links does: the file the families made from it name read again (or, with `from`, another
/// file in its place), each family's forms rebuilt from its object about the point it stood on, so its components stay.
pub(super) fn reload_mesh(s: &mut Session, p: &Value) -> R {
    let c = "reload_mesh";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the 3D model's file as Manage Links lists it, is required"))?;
    let from = string(c, p, "from")?;
    let of_it: Vec<(String, crate::mesh_in::Source)> = s
        .model
        .families
        .iter()
        .filter_map(|(n, f)| f.source.as_ref().filter(|src| src.path == path).map(|src| (n.clone(), src.clone())))
        .collect();
    let Some((_, first)) = of_it.first() else {
        return Err(bad(c, format!("no family of the project was made from `{path}`")));
    };
    let read_from = from.clone().unwrap_or_else(|| path.clone());
    let read_path = PathBuf::from(&read_from);
    let read = read_mesh(c, &read_path, first.units.as_deref(), first.up.as_deref())?;
    let kept = match &from {
        Some(_) => std::path::absolute(&read_path).unwrap_or(read_path.clone()).to_string_lossy().into_owned(),
        None => path.clone(),
    };
    let m = s.model_mut();
    let known: std::collections::HashSet<String> = m.materials.keys().cloned().collect();
    let mut colours: BTreeMap<String, [u8; 4]> = BTreeMap::new();
    let (mut reloaded, mut missing) = (Vec::new(), Vec::new());
    for (name, source) in of_it {
        let Some(object) = read.objects.iter().find(|o| o.name == source.object) else {
            missing.push(name);
            continue;
        };
        let forms = mesh_forms(object, source.origin, &mut colours);
        let Some(family) = m.families.get_mut(&name) else { continue };
        family.forms = forms;
        family.source = Some(crate::mesh_in::Source { path: kept.clone(), ..source });
        reloaded.push(name);
    }
    mesh_colours(m, &known, colours);
    Ok(json!({"path": kept, "reloaded": reloaded, "missing": missing}))
}
