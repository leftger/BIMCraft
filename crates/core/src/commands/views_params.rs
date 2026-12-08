#[allow(unused_imports)]
use super::*;

pub(super) fn paint(s: &mut Session, p: &Value) -> R {
    let c = "paint";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let face = string(c, p, "face")?;
    let material = match p.get("material") {
        None => return Err(bad(c, "`material` is required: a material's name, or null to take the paint off")),
        Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.trim().to_string()),
        Some(v) => return Err(bad(c, format!("`material` is a material's name, or null, not {v}"))),
    };
    if let Some(n) = material.as_ref().filter(|n| !m.materials.contains_key(*n)) {
        return Err(bad(c, format!("the library has no `{n}`; add it with `material`")));
    }
    let m = s.model_mut();
    for &id in &ids {
        let e = m.elements.get_mut(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        let (category, faces) = (e.category(), paint::faces(e.category()));
        let Some(params) = e.params_mut().filter(|_| !faces.is_empty()) else {
            return Err(bad(c, format!("{category} {id} has no face to paint")));
        };
        let touched: Vec<&str> = match face.as_deref() {
            Some(f) if faces.contains(&f) => vec![f],
            Some(f) => return Err(bad(c, format!("a {category} has no face `{f}`; its faces are {}", faces.join(", ")))),
            None => faces.to_vec(),
        };
        let mut now = params.get(paint::KEY).and_then(Value::as_object).cloned().unwrap_or_default();
        for f in touched {
            match &material {
                Some(n) => now.insert(f.to_string(), json!(n)),
                None => now.remove(f),
            };
        }
        if now.is_empty() {
            params.remove(paint::KEY);
        } else {
            params.insert(paint::KEY.into(), Value::Object(now));
        }
    }
    Ok(json!({"painted": ids}))
}

pub(crate) fn parameter(s: &mut Session, p: &Value) -> R {
    let c = "parameter";
    only(
        c,
        p,
        &[
            "name",
            "kind",
            "categories",
            "sets",
            "classification",
            "rename",
            "delete",
            "description",
            "group",
            "read_only",
            "scope",
            "dictionary",
            "vary_by_group",
        ],
    )?;
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    let m = s.model_mut();
    // Off the categories `gone`, the ones it was for: their elements' values of `name`, and their
    // schedules' column of it, and filtering and sorting by it. A component's value of its family's
    // parameter of that name is its family's, and stays.
    let clear = |m: &mut Model, name: &str, gone: &[String]| {
        let Model { families, elements, model_groups, detail_groups, .. } = m;
        // Group types' members too, so a group stays as its type has it.
        let held = model_groups.values_mut().chain(detail_groups.values_mut()).flat_map(|t| t.members.iter_mut().map(|x| &mut x.element));
        for e in elements.values_mut().chain(held) {
            if let Element::Schedule(sc) = e {
                if gone.contains(&sc.category()) {
                    sc.fields.retain(|f| f.name != name || f.formula.is_some());
                    sc.filters.retain(|f| f.field != name);
                    sc.sort.retain(|s| s.field != name);
                }
                continue;
            }
            let (cat, family) = (e.category(), e.family().and_then(|(f, _)| families.get(f)));
            if !gone.iter().any(|g| g == cat) || family.is_some_and(|f| f.parameters.iter().any(|q| q.name == name)) {
                continue;
            }
            if let Some(params) = e.params_mut() {
                params.remove(name);
            }
        }
        if gone.iter().any(|g| g == crate::materials::CATEGORY) {
            m.materials.values_mut().for_each(|x| {
                x.parameters.remove(name);
            });
        }
    };
    // A view filter with a rule on it keeps it: taking it away would change what the filter picks out.
    let in_use = |m: &Model, name: &str, gone: &[String]| {
        m.view_filters
            .iter()
            .find(|(_, f)| f.categories.iter().any(|k| gone.contains(k)) && f.rules.iter().any(|r| r.field == name))
            .map(|(n, _)| bad(c, format!("view filter `{n}` has a rule on `{name}`; take the rule off before the parameter goes")))
    };
    if flag(c, p, "delete")? {
        let Some(was) = m.parameters.get(&name).cloned() else {
            return Err(bad(c, format!("there's no parameter `{name}`")));
        };
        if let Some(e) = in_use(m, &name, &was.categories) {
            return Err(e);
        }
        m.parameters.remove(&name);
        clear(m, &name, &was.categories);
        return Ok(json!({"deleted": name}));
    }
    let mut param: ProjectParameter = m.parameters.get(&name).cloned().unwrap_or_default();
    if let Some(v) = p.get("description").filter(|v| !v.is_null()) {
        param.description = v.as_str().ok_or_else(|| bad(c, "`description` is text"))?.to_string();
    }
    // One of Revit's groups by its name or heading, else a heading of the project's own; blank, none.
    if let Some(v) = p.get("group").filter(|v| !v.is_null()) {
        param.group = crate::family::Under::read(v.as_str().ok_or_else(|| bad(c, "`group` is text"))?);
    }
    if let Some(v) = p.get("read_only").filter(|v| !v.is_null()) {
        param.read_only = v.as_bool().ok_or_else(|| bad(c, "`read_only` is true or false"))?;
    }
    match p.get("dictionary") {
        Some(Value::Null) => param.dictionary = None,
        Some(v) => {
            return Err(bad(
                c,
                format!(
                    "`dictionary` only takes null, which makes it a project parameter, not {v}; `parameter_import` brings a dictionary's"
                ),
            ));
        }
        None => {}
    }
    if let Some(v) = p.get("kind").filter(|v| !v.is_null()) {
        let kind: ParameterKind = serde_json::from_value(v.clone())
            .map_err(|_| bad(c, format!("`kind`: {v} isn't one of text, number, integer, length, area, volume, angle, yesno")))?;
        // Values of it: its categories' elements' own (a component's of its family's parameter of
        // that name aren't).
        let Model { families, elements, .. } = &*m;
        let valued = elements.values().any(|e| {
            let theirs = e.family().and_then(|(f, _)| families.get(f)).is_some_and(|f| f.parameters.iter().any(|q| q.name == name));
            param.categories.iter().any(|k| k == e.category()) && !theirs && e.params().is_some_and(|ps| ps.contains_key(&name))
        }) || !param.type_values.is_empty()
            || m.materials.values().any(|x| x.parameters.contains_key(&name));
        if kind != param.kind && valued {
            return Err(bad(c, format!("`{name}` has values of its kind; take them away before it holds another")));
        }
        param.kind = kind;
    }
    if let Some(v) = p.get("categories").filter(|v| !v.is_null()) {
        let list: Vec<String> =
            serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`categories` is a list of categories, not {v}")))?;
        if let Some(k) = list.iter().find(|k| !PARAMETER_CATEGORIES.contains(&category(k).as_str())) {
            return Err(bad(c, format!("`{k}` isn't a category it can be for; there are {}", PARAMETER_CATEGORIES.join(", "))));
        }
        let mut list: Vec<String> = list.iter().map(|k| category(k)).collect();
        list.sort();
        list.dedup();
        let gone: Vec<String> = param.categories.iter().filter(|k| !list.contains(k)).cloned().collect();
        if let Some(e) = in_use(m, &name, &gone) {
            return Err(e);
        }
        clear(m, &name, &gone);
        param.sets.retain(|k, _| list.contains(k));
        param.categories = list;
        crate::parameters::keep_type_values_of_categories(m, &mut param);
    }
    let mut reply = json!({});
    if let Some(v) = p.get("vary_by_group").filter(|v| !v.is_null()) {
        let vary = v.as_bool().ok_or_else(|| bad(c, format!("`vary_by_group` is true or false, not {v}")))?;
        // Aligned again: each group's members take their type's value.
        if param.vary_by_group && !vary {
            reply["aligned"] = json!(crate::groups::align(m, &name));
        }
        param.vary_by_group = vary;
    }
    if let Some(v) = p.get("scope").filter(|v| !v.is_null()) {
        let scope: Scope = serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`scope` is instance or type, not {v}")))?;
        if scope != param.scope {
            let (word, n) = crate::parameters::switch_scope(m, &name, &mut param, scope);
            reply[word] = json!(n);
        }
    }
    if let Some(v) = p.get("sets").filter(|v| !v.is_null()) {
        let map = v
            .as_object()
            .filter(|o| o.len() <= PARAMETER_CATEGORIES.len())
            .ok_or_else(|| bad(c, format!("`sets` maps a category to the property set its values go in, not {v}")))?;
        for (k, set) in map {
            match set {
                Value::Null => {
                    param.sets.remove(&category(k));
                }
                Value::String(n) => {
                    param.sets.insert(category(k), n.clone());
                }
                _ => return Err(bad(c, format!("`sets`: {k}'s set is a name, or null, not {set}"))),
            }
        }
    }
    if let Some(v) = p.get("classification") {
        param.classification = match v {
            Value::Null => None,
            v => Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`classification` is {{system, edition?}}: {e}")))?),
        };
    }
    let name = match string(c, p, "rename")? {
        Some(to) => {
            let to = to.trim().to_string();
            if to.is_empty() {
                return Err(bad(c, "`rename` needs a name"));
            }
            if to != name && m.parameters.contains_key(&to) {
                return Err(bad(c, format!("there's a parameter `{to}` already")));
            }
            if to != name
                && let Some(f) = crate::parameters::family_tied(m, &name)
            {
                return Err(bad(c, format!("family `{f}` has `{name}` tied to its definition, under this name; it has to keep it")));
            }
            m.parameters.remove(&name);
            m.library.renamed(&LibKind::Parameter, &name, &to);
            for b in &mut m.classification.bindings {
                for slot in std::iter::once(&mut b.parameter).chain(b.title.as_mut()) {
                    if *slot == name {
                        *slot = to.clone();
                    }
                }
            }
            for f in m.view_filters.values_mut().filter(|f| f.categories.iter().any(|k| param.categories.contains(k))) {
                f.rules.iter_mut().filter(|r| r.field == name).for_each(|r| r.field = to.clone());
            }
            for x in m.materials.values_mut() {
                if let Some(v) = x.parameters.remove(&name) {
                    x.parameters.insert(to.clone(), v);
                }
            }
            for e in m.elements.values_mut() {
                if let Element::Tag(t) = e
                    && t.label.as_deref() == Some(name.as_str())
                {
                    t.label = Some(to.clone());
                }
                if let Element::Schedule(sc) = e {
                    if param.categories.contains(&category(&sc.of)) {
                        for f in &mut sc.fields {
                            if let Some(text) = &mut f.formula {
                                *text = crate::parameters::rename_in_formula(text, &name, &to);
                            }
                        }
                        let swap = |n: &mut String| {
                            if *n == name {
                                *n = to.clone();
                            }
                        };
                        sc.fields.iter_mut().filter(|f| f.formula.is_none()).for_each(|f| swap(&mut f.name));
                        sc.filters.iter_mut().for_each(|f| swap(&mut f.field));
                        sc.sort.iter_mut().for_each(|s| swap(&mut s.field));
                    }
                    continue;
                }
                let cat = e.category();
                if param.categories.iter().any(|k| k == cat)
                    && let Some(params) = e.params_mut()
                    && let Some(v) = params.remove(&name)
                {
                    params.insert(to.clone(), v);
                }
            }
            // And group types' members, so a group stays as its type has it.
            for e in crate::groups::member_elements_mut(m) {
                if param.categories.iter().any(|k| k == e.category())
                    && let Some(params) = e.params_mut()
                    && let Some(v) = params.remove(&name)
                {
                    params.insert(to.clone(), v);
                }
            }
            to
        }
        None => name,
    };
    m.parameters.insert(name.clone(), param.clone());
    reply["name"] = json!(name);
    reply["parameter"] = json!(param);
    Ok(reply)
}

/// What `form`, `symbol`, `delete_form` and `delete_symbol` did, for `dry_run`'s `changes`.
#[derive(Default)]
pub(super) struct Patches {
    forms_replaced: usize,
    forms_patched: Vec<Id>,
    forms_deleted: Vec<Id>,
    symbols_replaced: usize,
    symbols_patched: Vec<Id>,
    symbols_deleted: Vec<Id>,
    planes_replaced: usize,
    planes_patched: Vec<Id>,
    planes_deleted: Vec<String>,
    lines_replaced: usize,
    lines_patched: Vec<Id>,
    lines_deleted: Vec<String>,
    dimensions_replaced: usize,
    dimensions_patched: Vec<Id>,
    dimensions_deleted: Vec<Id>,
    /// Dimensions taken away with what they measured to, or for measuring to nothing (`invalid_dimensions`).
    dimensions_dropped: usize,
    /// Parameters `parameter` renamed, from and to.
    params_renamed: Vec<(String, String)>,
    /// What changes the components of the family: values moved onto them or off them, renamed, taken away.
    component_ops: Vec<ComponentOp>,
    /// Nested families loaded (by name), taken away; nested instances replaced (how many), patched, added, deleted.
    nested_loaded: Vec<String>,
    nested_deleted: Vec<String>,
    instances_replaced: usize,
    instances_patched: Vec<Id>,
    instances_added: usize,
    instances_deleted: Vec<Id>,
    /// The shared nested families a load asked about (the target had them otherwise).
    shared_asked: Vec<String>,
}

/// A change to one component's (or family door's or window's) own values, which an edit of its family's parameters makes.
pub(super) enum ComponentOp {
    Set(Id, String, Value),
    Remove(Id, String),
    Rename(Id, String, String),
}

impl ComponentOp {
    fn apply(&self, m: &mut Model) {
        let id = match self {
            ComponentOp::Set(id, ..) | ComponentOp::Remove(id, _) | ComponentOp::Rename(id, ..) => *id,
        };
        let Some(ps) = m.elements.get_mut(id).and_then(Element::params_mut) else { return };
        match self {
            ComponentOp::Set(_, k, v) => {
                ps.insert(k.clone(), v.clone());
            }
            ComponentOp::Remove(_, k) => {
                ps.remove(k);
            }
            ComponentOp::Rename(_, from, to) => {
                if let Some(v) = ps.remove(from) {
                    ps.insert(to.clone(), v);
                }
            }
        }
    }
}

/// An element of a family: its id, its type and its own values.
pub(super) type FamilyUser<'a> = (Id, &'a str, Option<&'a BTreeMap<String, Value>>);

/// Each element of family `family`, with its type and its own values.
pub(super) fn family_users<'a>(m: &'a Model, family: &str) -> Vec<FamilyUser<'a>> {
    m.elements.iter().filter_map(|(id, e)| e.family().filter(|(f, _)| *f == family).map(|(_, t)| (*id, t, e.params()))).collect()
}

/// One parameter of family `f` (`family` in `m`) edited as Revit's Edit Parameter does, or added: `patch` merged over what
/// it holds (`null` taking a field away), then renamed (`rename`, keeping its GUID, every formula and reference following
/// it) and switched between type and instance with what its types and components hold moved, not lost: type to instance,
/// each component takes its type's value (a type with none placed loses it); instance to type, each type takes the value
/// its components agree on, refused where they don't. A shared parameter's name and kind are its definition's.
pub(super) fn patch_parameter(
    c: &str,
    family: &str,
    f: &mut crate::family::Family,
    m: &Model,
    patch: &Value,
    patches: &mut Patches,
) -> Result<(), String> {
    let Value::Object(map) = patch else {
        return Err(bad(c, format!("`parameter` must be {{name, …the parameter's fields}}, not {patch}")));
    };
    let name = map.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty());
    let name = name.ok_or_else(|| bad(c, "`parameter` needs the parameter's `name`"))?.to_string();
    let mut fields = map.clone();
    fields.remove("name");
    let rename = match fields.remove("rename") {
        None | Some(Value::Null) => None,
        Some(Value::String(to)) if !to.trim().is_empty() => Some(to.trim().to_string()),
        Some(v) => return Err(bad(c, format!("`parameter`: `rename` is the parameter's new name, not {v}"))),
    };
    // One of Revit's groups, or a heading of the family's own: one line of text.
    if let Some(g) = fields.get("group").filter(|g| !g.is_null())
        && !g.as_str().and_then(crate::family::Under::read).is_some_and(|u| u.check("").is_ok())
    {
        let groups: Vec<&str> = crate::family::Group::ALL.iter().map(|g| g.key()).collect();
        return Err(bad(
            c,
            format!(
                "parameter `{name}`: `group` is one of {}, or a heading of its own up to {MAX_TEXT} characters on one line, not {g}",
                groups.join(", ")
            ),
        ));
    }
    let at = f.parameters.iter().position(|q| q.name == name);
    let was = at.and_then(|i| f.parameters.get(i).cloned());
    let mut whole = match &was {
        Some(q) => serde_json::to_value(q).map_err(|e| bad(c, e))?,
        None => json!({}),
    };
    merge(&mut whole, &Value::Object(fields));
    whole["name"] = json!(name);
    let now: crate::family::Parameter =
        serde_json::from_value(whole).map_err(|e| bad(c, format!("parameter `{name}` of family \"{family}\": {e}")))?;
    if let Some(q) = &was
        && q.shared.is_some()
        && q.shared == now.shared
    {
        if q.kind != now.kind {
            return Err(bad(
                c,
                format!("parameter `{name}` is shared: its kind is its shared definition's; take `shared` off to change it"),
            ));
        }
        if rename.is_some() {
            return Err(bad(
                c,
                format!("parameter `{name}` is shared: its name is its shared definition's; take `shared` off to rename it"),
            ));
        }
    }
    let switched = was.as_ref().is_some_and(|q| q.instance != now.instance);
    match at {
        Some(i) => f.parameters[i] = now.clone(),
        None => f.parameters.push(now.clone()),
    }
    let users = family_users(m, family);
    if switched && now.instance {
        // Type to instance: each component takes its type's value as its own, unless it holds one.
        for (id, ty, own) in &users {
            if own.is_some_and(|o| o.contains_key(&name)) {
                continue;
            }
            if let Some(v) = f.types.get(*ty).and_then(|t| t.get(&name)) {
                patches.component_ops.push(ComponentOp::Set(*id, name.clone(), v.clone()));
            }
        }
        f.types.values_mut().for_each(|t| {
            t.remove(&name);
        });
    } else if switched {
        // Instance to type: each type takes what its components hold, the family's value where they hold none of their own.
        let default = was.as_ref().map(|q| q.value.clone()).unwrap_or_default();
        let read = |v: &Value| crate::family::read(&now, v).map_err(|e| bad(c, e));
        let mut by_type: BTreeMap<&str, Vec<(Id, Value)>> = BTreeMap::new();
        for (id, ty, own) in &users {
            let v = own.and_then(|o| o.get(&name)).cloned().unwrap_or_else(|| default.clone());
            by_type.entry(ty).or_default().push((*id, v));
        }
        for (ty, held) in by_type {
            let Some((_, first)) = held.first() else { continue };
            let first_val = read(first)?;
            let mut said = Vec::new();
            for (_, v) in &held {
                let x = read(v)?;
                if !said.contains(&x) {
                    said.push(x);
                }
            }
            if said.len() > 1 {
                let ids: Vec<String> = held.iter().map(|(id, _)| id.to_string()).collect();
                let vals: Vec<String> = said
                    .iter()
                    .map(|v| match v {
                        crate::family::Val::Number(x) => x.to_string(),
                        crate::family::Val::Text(t) => format!("`{t}`"),
                    })
                    .collect();
                return Err(bad(
                    c,
                    format!(
                        "parameter `{name}`: components {} of type `{ty}` hold {}; make them agree, or put them in types of their \
                         own, before it is a type parameter",
                        ids.join(", "),
                        vals.join(" and ")
                    ),
                ));
            }
            if first_val != read(&default)?
                && let Some(t) = f.types.get_mut(ty)
            {
                t.insert(name.clone(), first.clone());
            }
        }
        for (id, _, own) in &users {
            if own.is_some_and(|o| o.contains_key(&name)) {
                patches.component_ops.push(ComponentOp::Remove(*id, name.clone()));
            }
        }
    }
    // Given a formula, it is worked out from then on, as Revit's is: what its types and its components held of it goes.
    if now.driven().is_some() {
        f.types.values_mut().for_each(|t| {
            t.remove(&name);
        });
        patches.component_ops.retain(|op| !matches!(op, ComponentOp::Set(_, n, _) | ComponentOp::Remove(_, n) if *n == name));
        for (id, _, own) in &users {
            if own.is_some_and(|o| o.contains_key(&name)) {
                patches.component_ops.push(ComponentOp::Remove(*id, name.clone()));
            }
        }
    }
    if let Some(to) = rename
        && to != name
    {
        if f.parameters.iter().any(|q| q.name == to) {
            return Err(bad(c, format!("family \"{family}\" has a parameter `{to}` already")));
        }
        f.rename_parameter(&name, &to);
        for (id, _, _) in &users {
            patches.component_ops.push(ComponentOp::Rename(*id, name.clone(), to.clone()));
        }
        patches.params_renamed.push((name, to));
    }
    Ok(())
}

/// Parameter `name` of family `f` taken away, with its types' and its components' values of it; what still names it is
/// [`crate::family::Family::problems`]'s to refuse.
pub(super) fn delete_parameter(
    c: &str,
    family: &str,
    f: &mut crate::family::Family,
    m: &Model,
    name: &Value,
    patches: &mut Patches,
) -> Result<(), String> {
    let Some(name) = name.as_str() else {
        return Err(bad(c, format!("`delete_parameter` lists parameters' names, not {name}")));
    };
    let Some(at) = f.parameters.iter().position(|q| q.name == name) else {
        return Err(bad(c, format!("family \"{family}\" has no parameter `{name}` to delete")));
    };
    f.parameters.remove(at);
    f.types.values_mut().for_each(|t| {
        t.remove(name);
    });
    for (id, _, own) in family_users(m, family) {
        if own.is_some_and(|o| o.contains_key(name)) {
            patches.component_ops.push(ComponentOp::Remove(id, name.to_string()));
        }
    }
    Ok(())
}

/// A family to load from `v`: `{path}` (a family file) or `{definition}` (a family as a file holds it), read strictly; and
/// the name it gives itself (`name`, else the file's, else the file's stem).
pub(super) fn family_source(c: &str, v: &Value) -> Result<(crate::family::Family, Option<String>), String> {
    let path = v.get("path").filter(|x| !x.is_null());
    let definition = v.get("definition").filter(|x| !x.is_null());
    let (mut fields, stem) = match (path, definition) {
        (Some(_), Some(_)) => return Err(bad(c, "`path` or `definition`, not both: the family loaded comes from one")),
        (Some(path), None) => {
            let path = PathBuf::from(path.as_str().ok_or_else(|| bad(c, "`path` is a file's path"))?);
            let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
            if size >= MAX_FILE {
                return Err(bad(c, format!("{} is too large ({size} bytes)", path.display())));
            }
            let text = std::fs::read_to_string(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let loaded: Value = serde_json::from_str(&text).map_err(|e| bad(c, format!("{} is not a family: {e}", path.display())))?;
            let Value::Object(fields) = loaded else {
                return Err(bad(c, format!("{} is not a family: it isn't an object", path.display())));
            };
            (fields, path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        }
        (None, Some(Value::Object(fields))) => (fields.clone(), None),
        (None, Some(_)) => return Err(bad(c, "`definition` is a family as a family file holds it, an object")),
        (None, None) => return Err(bad(c, "the family to load: its `path` or its `definition`")),
    };
    let own = fields.remove("name").and_then(|n| n.as_str().map(str::to_string));
    let family = serde_json::from_value(Value::Object(fields)).map_err(|e| bad(c, format!("the family loaded: {e}")))?;
    let name = v.get("name").and_then(Value::as_str).map(str::to_string).or(own).or(stem);
    Ok((family, name))
}

/// The answers to "Shared Family Already Loaded" a command gives: `{name: "project" | "family"}`.
pub(super) fn shared_answers(c: &str, v: Option<&Value>) -> Result<BTreeMap<String, crate::family::Keep>, String> {
    match v {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| bad(c, format!("`shared_nested` is {{name: \"project\" | \"family\"}}, a shared nested family's version: {e}"))),
    }
}

/// Family `f`'s nested families and instances, as `p` asks: a family loaded into it (`nest`), the whole lists replaced
/// (`nested`, `nested_instances`), an instance patched or added (`nested_instance`), some taken away (`delete_nested`,
/// `delete_nested_instance`). `name` is the family's own, which it can't nest.
pub(super) fn nested_edits(c: &str, name: &str, f: &mut crate::family::Family, p: &Value, patches: &mut Patches) -> Result<(), String> {
    let field = |key: &str, e: serde_json::Error| bad(c, format!("`{key}`: {e}"));
    if let Some(v) = p.get("nested").filter(|v| !v.is_null()) {
        let mut list: Vec<crate::family::NestedFamily> = serde_json::from_value(v.clone()).map_err(|e| field("nested", e))?;
        crate::library::keep_parts(&mut f.nested, &mut list);
        f.nested = list;
    }
    if let Some(v) = p.get("nest").filter(|v| !v.is_null()) {
        if !v.is_object() {
            return Err(bad(c, "`nest` is {path | definition, name?, overwrite?, shared_nested?}: a family loaded into this one"));
        }
        let (incoming, given) = family_source(c, v)?;
        let nested_name = given.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let nested_name = nested_name.ok_or_else(|| bad(c, "`nest` needs the nested family's `name`"))?;
        if nested_name == name || incoming.nests(name) {
            return Err(bad(c, format!("`{nested_name}`: a family can't be loaded into itself, nor into a family it nests")));
        }
        let overwrite = match v.get("overwrite").and_then(Value::as_str) {
            None => None,
            Some("version") => Some(true),
            Some("version_and_values") => Some(false),
            Some("no") => {
                if f.nested_family(&nested_name).is_some() {
                    return Ok(());
                }
                None
            }
            Some(o) => return Err(bad(c, format!("`nest`'s `overwrite` is no, version or version_and_values, not `{o}`"))),
        };
        let answers = shared_answers(c, v.get("shared_nested"))?;
        let done =
            crate::family::nested::nest_with_instances(&mut f.nested, &mut f.nested_instances, &nested_name, incoming, overwrite, &answers)
                .map_err(|e| bad(c, e))?;
        patches.shared_asked.extend(done.shared_asked);
        patches.nested_loaded.extend(done.shared_added);
        if !done.unchanged {
            patches.nested_loaded.push(nested_name);
        }
    }
    // A host given by its name, as the Work Plane dialog names it, is that plane.
    let named_host = |f: &crate::family::Family, v: &mut Value| -> Result<(), String> {
        if let Some(Value::String(h)) = v.get("host") {
            let found = f.plane_set().by_name(h).ok_or_else(|| bad(c, format!("there's no plane `{h}` to place on")))?;
            v["host"] = serde_json::to_value(found).map_err(|e| bad(c, e))?;
        }
        Ok(())
    };
    if let Some(Value::Array(list)) = p.get("nested_instances") {
        let mut list = list.clone();
        for v in &mut list {
            named_host(f, v)?;
        }
        let mut given: Vec<crate::family::NestedInstance> =
            serde_json::from_value(Value::Array(list)).map_err(|e| field("nested_instances", e))?;
        crate::library::keep_parts(&mut f.nested_instances, &mut given);
        patches.instances_replaced = given.len();
        f.nested_instances = given;
    } else if let Some(v) = p.get("nested_instances").filter(|v| !v.is_null()) {
        return Err(bad(c, format!("`nested_instances` is a list of nested instances, not {v}")));
    }
    if let Some(v) = p.get("nested_instance").filter(|v| !v.is_null()) {
        let mut v = v.clone();
        named_host(f, &mut v)?;
        if v.get("id").is_none() && v.get("guid").is_none() {
            let inst: crate::family::NestedInstance = serde_json::from_value(v).map_err(|e| field("nested_instance", e))?;
            f.nested_instances.push(inst);
            patches.instances_added += 1;
        } else {
            patches.instances_patched.push(patch_part(c, name, &mut f.nested_instances, &v, "nested_instance")?);
        }
    }
    match p.get("delete_nested_instance") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                patches.instances_deleted.push(take_part(c, name, &mut f.nested_instances, v, "nested_instance")?);
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_nested_instance` is a list of ids or GUIDs, not {v}"))),
    }
    match p.get("delete_nested") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                let gone = v.as_str().ok_or_else(|| bad(c, format!("`delete_nested` is a list of nested families' names, not {v}")))?;
                let at = f.nested.iter().position(|n| n.name == gone).ok_or_else(|| bad(c, format!("it nests no family `{gone}`")))?;
                let users: Vec<String> =
                    f.nested_instances.iter().enumerate().filter(|(_, n)| n.family == gone).map(|(i, _)| (i + 1).to_string()).collect();
                if !users.is_empty() {
                    return Err(bad(c, format!("nested instances {} place `{gone}`; delete them first", users.join(", "))));
                }
                f.nested.remove(at);
                patches.nested_deleted.push(gone.to_string());
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_nested` is a list of nested families' names, not {v}"))),
    }
    Ok(())
}

/// Explicit reloads retain part identities and project-only types. Instance overrides stay on their elements.
pub(crate) fn family_reload(mut incoming: crate::family::Family, old: &crate::family::Family, keep_values: bool) -> crate::family::Family {
    // What stands of the family was placed against its origin as it was: kept, so it stays put where the origin moves (O1).
    incoming.placed_origin = old.placed_origin;
    // Keep incoming defaults on new types before replacing the family's defaults.
    if keep_values {
        for (name, values) in &mut incoming.types {
            if !old.types.contains_key(name) {
                for p in incoming.parameters.iter().filter(|p| !p.instance && !p.reporting && p.formula.is_none()) {
                    values.entry(p.name.clone()).or_insert_with(|| p.value.clone());
                }
            }
        }
    }
    for (name, values) in &old.types {
        let only_in_project = !incoming.types.contains_key(name);
        let target = incoming.types.entry(name.clone()).or_default();
        if keep_values || only_in_project {
            for p in incoming.parameters.iter().filter(|p| !p.instance) {
                if let Some(q) = old.reload_source(p) {
                    target.insert(p.name.clone(), values.get(&q.name).unwrap_or(&q.value).clone());
                }
            }
        }
    }
    if keep_values {
        for p in &mut incoming.parameters {
            if let Some(q) = old.reload_source(p) {
                p.value.clone_from(&q.value);
            }
        }
    }
    let mut old = old.clone();
    crate::library::keep_parts(&mut old.forms, &mut incoming.forms);
    old.forms.iter().zip(incoming.forms.iter_mut()).for_each(|(o, n)| n.keep_lines(o));
    crate::library::keep_parts(&mut old.symbols, &mut incoming.symbols);
    crate::library::keep_parts(&mut old.connectors, &mut incoming.connectors);
    crate::library::keep_parts(&mut old.planes, &mut incoming.planes);
    crate::library::keep_parts(&mut old.lines, &mut incoming.lines);
    crate::library::keep_parts(&mut old.dimensions, &mut incoming.dimensions);
    crate::library::keep_parts(&mut old.nested, &mut incoming.nested);
    crate::library::keep_parts(&mut old.nested_instances, &mut incoming.nested_instances);
    incoming
}

/// A reload keeps the project identity of a renamed shared parameter and any value a placed element holds for it.
pub(super) fn reload_parameter_names(m: &mut Model, name: &str, incoming: &crate::family::Family) -> Result<(), String> {
    let Some(old) = m.families.get(name) else { return Ok(()) };
    let names = crate::family::reload::ReloadNames::between(old, incoming);
    m.library.rename_family_parameters(name, &names);
    if !names.checks_values() {
        return Ok(());
    }
    let held = |e: &Element| e.family().is_some_and(|(f, _)| f == name) && e.params().is_some_and(|p| !p.is_empty());
    // Look up the users before mutating, so elements of other families keep their revision stamps.
    let ids: Vec<_> = m.elements.iter().filter(|(_, e)| held(e)).map(|(id, _)| *id).collect();
    for id in ids {
        if let Some(values) = m.elements.get_mut(id).and_then(Element::params_mut) {
            names.move_values(values).map_err(|e| format!("element {id}: {e}"))?;
        }
    }
    for e in crate::groups::member_elements_mut(m).filter(|e| held(e)) {
        if let Some(values) = e.params_mut() {
            names.move_values(values).map_err(|e| format!("group member of family `{name}`: {e}"))?;
        }
    }
    Ok(())
}

/// A project's families: read one (`family {name}` alone costs no undo step), change one, make one
/// or take one away. The whole change is worked out and checked before the model is touched, so
/// reading and `dry_run` leave the project as they found it, and a family [`Model::check`] would
/// refuse is never put in it: every error it has comes back at once, its warnings with them.
pub(super) fn family(s: &mut Session, p: &Value) -> R {
    let c = "family";
    let overwrite = match p.get("overwrite") {
        None => None,
        Some(Value::String(v)) if matches!(v.as_str(), "no" | "version" | "version_and_values") => Some(v.clone()),
        Some(_) => return Err(bad(c, "`overwrite` must be no, version, or version_and_values")),
    };
    let definition = p.get("definition").filter(|v| !v.is_null());
    let path = string(c, p, "path")?;
    if path.is_some() && definition.is_some() {
        return Err(bad(c, "`path` or `definition`, not both: the family loaded comes from one"));
    }
    if overwrite.is_some() && path.is_none() && definition.is_none() {
        return Err(bad(c, "`overwrite` is only for loading a family with `path` or `definition`"));
    }
    // The answers to "Shared Family Already Loaded" (`shared_nested`), the caller's as `overwrite` is; `shared` is the family's
    // own option.
    let answers = shared_answers(c, p.get("shared_nested"))?;
    // From a file, or a definition as a file holds it: its fields under the name given, else its own, else the file's.
    let mut p = p.clone();
    let loaded = match (path, definition) {
        (Some(path), _) => {
            let path = PathBuf::from(path);
            let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
            if size >= MAX_FILE {
                return Err(bad(c, format!("{} is too large ({size} bytes)", path.display())));
            }
            let text = std::fs::read_to_string(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let loaded: Value = serde_json::from_str(&text).map_err(|e| bad(c, format!("{} is not a family: {e}", path.display())))?;
            let Value::Object(fields) = loaded else {
                return Err(bad(c, format!("{} is not a family: it isn't an object", path.display())));
            };
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let file = path.file_name().map(|s| s.to_string_lossy().into_owned());
            Some((fields, json!(stem), file))
        }
        // A command's own definition is read strictly, as any command's params are: a misspelled field is an error.
        (None, Some(definition)) => {
            let Value::Object(mut fields) = definition.clone() else {
                return Err(bad(c, "`definition` is a family as a family file holds it, an object"));
            };
            let own = fields.remove("name");
            serde_json::from_value::<crate::family::Family>(Value::Object(fields.clone()))
                .map_err(|e| bad(c, format!("`definition`: {e}")))?;
            if let Some(own) = own {
                fields.insert("name".into(), own);
            }
            Some((fields, Value::Null, None))
        }
        (None, None) => None,
    };
    let loading = loaded.is_some();
    // What a file at `path` holds that isn't a family's: left out, as older files keep opening, and said in `warnings`.
    let mut left_out: Vec<String> = Vec::new();
    if let Some((mut fields, stem, file)) = loaded {
        let name = p.get("name").filter(|v| !v.is_null()).cloned().or_else(|| fields.remove("name")).unwrap_or(stem);
        if !name.as_str().is_some_and(|n| !n.trim().is_empty()) {
            return Err(bad(c, "`name` must be a nonempty family name"));
        }
        // Only the family it holds: what a file says to rename or delete isn't for it to say.
        let mut family: Map<String, Value> = [
            "category",
            "kind",
            "ifc",
            "parameters",
            "types",
            "forms",
            "symbols",
            "operation",
            "connectors",
            "adaptive",
            "planes",
            "lines",
            "dimensions",
            "nested",
            "nested_instances",
        ]
        .into_iter()
        .filter_map(|k| fields.remove(k).map(|v| (k.to_string(), v)))
        .collect();
        // Keep file fields canonical until its replacement policy has built the incoming definition.
        for key in crate::family::OPTION_KEYS {
            if let Some(value) = fields.remove(key) {
                family.insert(key.into(), value);
            }
        }
        // The origin its instances were placed against is the project's record, kept as the project has it (O1).
        fields.remove("placed_origin");
        if let Some(file) = file {
            left_out = fields.keys().map(|k| format!("`{k}` in {file} is not a family's and was left out")).collect();
        }
        if let Some(policy) = &overwrite {
            let name =
                name.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` must be a nonempty family name"))?;
            if let Some(old) = s.model.families.get(name) {
                let incoming =
                    if policy == "no" { old.clone() } else { serde_json::from_value(Value::Object(family)).map_err(|e| bad(c, e))? };
                if policy == "no" || incoming == *old {
                    let (_, mut warnings) = old.problems(&|m| s.model.materials.contains_key(m));
                    warnings.extend(left_out);
                    let mut reply = family_reply(name, old, &warnings);
                    reply["overwritten"] = json!(false);
                    if flag(c, &p, "dry_run")? {
                        reply["dry_run"] = json!(true);
                        reply["ok"] = json!(true);
                        reply["changes"] = family_changes(Some(old), old, &Patches::default(), None);
                    }
                    return Ok(reply);
                }
                let reloaded = family_reload(incoming, old, policy == "version");
                family = serde_json::from_value(serde_json::to_value(reloaded).map_err(|e| bad(c, e))?).map_err(|e| bad(c, e))?;
            }
        }
        // A file holds the definition's names; translate only after applying its reload policy.
        if let Some(options) = crate::family::Family::options_from_fields(&mut family) {
            family.insert("options".into(), options);
        }
        for (field, command) in [("planes", "ref_planes"), ("lines", "ref_lines")] {
            if let Some(value) = family.remove(field) {
                family.insert(command.into(), value);
            }
        }
        family.insert("name".into(), name);
        // How a dimension that measures to nothing is dealt with is the caller's, not the file's.
        if let Some(v) = p.get("invalid_dimensions") {
            family.insert("invalid_dimensions".into(), v.clone());
        }
        // `dry_run` is the caller's, not the file's: a dry run of a file loads nothing.
        if let Some(dry) = p.get("dry_run") {
            family.insert("dry_run".into(), dry.clone());
        }
        p = Value::Object(family);
    }
    // The family to read, change or delete; without a name, the project's families are listed.
    let name = string(c, &p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    // Saved to a file a family of the project's is: the file `path` loads it back from.
    if let Some(file) = string(c, &p, "save")? {
        let name = name.ok_or_else(|| bad(c, "`name` is required: the family to save"))?;
        let f = s.model.families.get(&name).ok_or_else(|| bad(c, format!("there's no family `{name}` to save")))?;
        if flag(c, &p, "dry_run")? {
            return Ok(json!({"name": name, "dry_run": true, "ok": true, "path": file, "saved": false}));
        }
        let mut v = serde_json::to_value(f).map_err(|e| bad(c, e))?;
        v["name"] = json!(name);
        let text = serde_json::to_string_pretty(&v).map_err(|e| bad(c, e))?;
        std::fs::write(&file, text).map_err(|e| bad(c, format!("{file}: {e}")))?;
        return Ok(json!({"saved": name, "path": file}));
    }
    let users = |m: &Model, name: &str| -> Vec<Id> {
        m.elements.iter().filter(|(_, e)| e.family().is_some_and(|(f, _)| f == name)).map(|(id, _)| *id).collect()
    };
    let Some(name) = name else {
        if flag(c, &p, "delete")? || p.get("rename").is_some_and(|v| !v.is_null()) {
            return Err(bad(c, "`name` is required: the family's"));
        }
        let families: Vec<Value> = s
            .model
            .families
            .iter()
            .map(|(n, f)| {
                json!({"name": n, "category": f.category, "space": f.space(), "scale_with_view": f.scale_with_view,
                    "text_upright": f.text_upright, "text_rotates": f.text_rotates, "types": f.types.len(), "forms": f.forms.len(),
                    "symbols": f.symbols.len()})
            })
            .collect();
        return Ok(json!({"families": families}));
    };
    let dry = flag(c, &p, "dry_run")?;
    if flag(c, &p, "delete")? {
        if !s.model.families.contains_key(&name) {
            return Err(bad(c, format!("there's no family `{name}`")));
        }
        let used = users(&s.model, &name);
        if !used.is_empty() {
            let ids: Vec<String> = used.iter().map(Id::to_string).collect();
            return Err(bad(c, format!("elements {} are of `{name}`; delete them first", ids.join(", "))));
        }
        if dry {
            let mut changes = family_changes(None, &Default::default(), &Patches::default(), None);
            changes["deleted"] = json!(true);
            return Ok(json!({"name": name, "dry_run": true, "ok": true, "warnings": [], "changes": changes}));
        }
        s.model_mut().families.remove(&name);
        return Ok(json!({"deleted": name, "warnings": []}));
    }
    // Read it, which changes nothing and costs no undo step: what it is, each of its types' values
    // worked out, and what's worth knowing. `dry_run` reads it the same way and says it changed nothing.
    let keys = [
        "category",
        "kind",
        "ifc",
        "parameters",
        "forms",
        "symbols",
        "operation",
        "connectors",
        "adaptive",
        "types",
        "rename",
        "form",
        "symbol",
        "delete_form",
        "delete_symbol",
        "parameter",
        "delete_parameter",
        "ref_planes",
        "ref_lines",
        "ref_plane",
        "ref_line",
        "delete_ref_plane",
        "delete_ref_line",
        "options",
        "dimensions",
        "dimension",
        "delete_dimension",
        "nested",
        "nested_instances",
        "nest",
        "nested_instance",
        "delete_nested",
        "delete_nested_instance",
    ];
    // Its dimensions solved for a type, which changes nothing: where its planes go, and each dimension's lengths.
    if let Some(type_name) = string(c, &p, "solve")? {
        let f = s.model.families.get(&name).ok_or_else(|| bad(c, format!("there's no family `{name}`")))?;
        let values = f.values(&type_name, &BTreeMap::new()).map_err(|e| bad(c, e))?;
        let flexed = f.flexed(&values).map_err(|e| bad(c, e))?;
        let planes: Vec<Value> = flexed
            .planes
            .iter()
            .filter(|q| !q.datum())
            .map(|q| {
                json!({"guid": q.guid, "id": q.id, "name": q.name, "offset": crate::view3d::dot(q.start, q.frame().z), "start": q.start, "end": q.end})
            })
            .collect();
        // Each form's ends and its sketch's lines, worked out for the type.
        let forms: Vec<Value> = flexed
            .forms
            .iter()
            .map(|x| {
                let listed = |lines: &[crate::family::sketch::FormLine]| -> Vec<Value> {
                    lines
                        .iter()
                        .filter_map(|l| {
                            let drawn = l.curve(&mut |e| crate::family::worth(e, &values)).ok()?;
                            Some(match drawn.curve {
                                crate::curves::Curve::Circle { centre, radius } => {
                                    json!({"guid": l.guid, "id": l.id, "centre": [centre.0, centre.1], "radius": radius})
                                }
                                c => {
                                    json!({"guid": l.guid, "id": l.id, "start": [c.start().0, c.start().1], "end": [c.end().0, c.end().1]})
                                }
                            })
                        })
                        .collect()
                };
                // Its sketch and a Blend's top in the host's axes; a sweep's profiles apart, each in its own plane's axes.
                let mut sketch = listed(&x.sketch);
                sketch.extend(listed(&x.top));
                let mut out = json!({"guid": x.guid, "id": x.id, "from": x.from, "to": x.to, "sketch": sketch});
                if let Some(sw) = &x.sweep {
                    let mut profiles = vec![listed(&sw.profile)];
                    if !sw.end.is_empty() {
                        profiles.push(listed(&sw.end));
                    }
                    out["profiles"] = json!(profiles);
                }
                out
            })
            .collect();
        // Each reference line where the type has it: turned and moved by its constraints (F7c).
        let lines: Vec<Value> = flexed.lines.iter().map(|l| json!({"guid": l.guid, "id": l.id, "start": l.start, "end": l.end})).collect();
        let lengths = f.measured(&values).map_err(|e| bad(c, e))?;
        let dims: Vec<Value> =
            f.dimensions.iter().zip(lengths).map(|(d, l)| json!({"guid": d.guid, "id": d.id, "label": d.label, "lengths": l})).collect();
        return Ok(json!({"name": name, "type": type_name, "planes": planes, "lines": lines, "forms": forms, "dimensions": dims}));
    }
    if !keys.iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null())) {
        let f = s.model.families.get(&name).ok_or_else(|| bad(c, format!("there's no family `{name}`")))?;
        let (_, warnings) = f.problems(&|m| s.model.materials.contains_key(m));
        let mut reply = family_reply(&name, f, &warnings);
        // What a file from before may hold and a change to it refuses until it is mended.
        let errors = f.unknown_names();
        if !errors.is_empty() {
            reply["errors"] = json!(errors);
        }
        if dry {
            reply["dry_run"] = json!(true);
            reply["ok"] = json!(true);
            reply["changes"] = family_changes(Some(f), f, &Patches::default(), None);
        }
        return Ok(reply);
    }
    let was = s.model.families.get(&name).cloned();
    let mut f = if overwrite.is_some() { Default::default() } else { was.clone().unwrap_or_default() };
    let field = |key: &str, e: serde_json::Error| bad(c, format!("`{key}`: {e}"));
    let mut patches = Patches::default();
    if let Some(v) = p.get("category").filter(|v| !v.is_null()) {
        f.category = serde_json::from_value(v.clone()).map_err(|e| field("category", e))?;
    }
    if let Some(v) = p.get("parameters").filter(|v| !v.is_null()) {
        f.parameters = serde_json::from_value(v.clone()).map_err(|e| field("parameters", e))?;
    }
    // One parameter edited, renamed or switched between type and instance, and parameters taken away.
    if let Some(v) = p.get("parameter").filter(|v| !v.is_null()) {
        patch_parameter(c, &name, &mut f, &s.model, v, &mut patches)?;
    }
    match p.get("delete_parameter") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                delete_parameter(c, &name, &mut f, &s.model, v, &mut patches)?;
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_parameter` is a list of parameters' names, not {v}"))),
    }
    // The names elements hold something else under, whichever way a parameter came by its name.
    if ["parameters", "parameter"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null())) {
        if let Some(q) = f.parameters.iter().find(|q| paint::reserved(&q.name)) {
            return Err(bad(c, format!("parameter `{}`: an element holds its paint under that name; name it otherwise", q.name)));
        }
        if let Some(q) = f.parameters.iter().find(|q| massing::reserved(&q.name)) {
            return Err(bad(c, format!("parameter `{}`: a component holds nothing of a mass under that name; name it otherwise", q.name)));
        }
        if let Some(q) = f.parameters.iter().find(|q| phasing::reserved(&q.name)) {
            return Err(bad(
                c,
                format!("parameter `{}`: a component holds its phase and its design option under that name; name it otherwise", q.name),
            ));
        }
    }
    if let Some(v) = p.get("adaptive") {
        f.adaptive = serde_json::from_value(v.clone()).map_err(|e| field("adaptive", e))?;
    }
    // Its reference planes and lines, before the forms that may be drawn on them: whole lists replaced (the datums, pinned,
    // stay first and as they are) or one patched by its id or GUID.
    if let Some(v) = p.get("ref_planes").filter(|v| !v.is_null()) {
        let given: Vec<crate::family::RefPlane> = serde_json::from_value(v.clone()).map_err(|e| field("ref_planes", e))?;
        let mut own = Vec::new();
        for plane in given {
            if !plane.datum() {
                own.push(plane);
            } else if !plane.as_datum() {
                return Err(bad(c, format!("`ref_planes`: {} is a datum, pinned: it can't be moved or changed", plane.name)));
            }
        }
        crate::library::keep_parts(f.planes.get_mut(3..).unwrap_or_default(), &mut own);
        patches.planes_replaced = own.len();
        f.planes.truncate(3);
        f.planes.extend(own);
    }
    if let Some(v) = p.get("ref_plane").filter(|v| !v.is_null()) {
        not_datum(c, v.get("guid").or_else(|| v.get("id")))?;
        patches.planes_patched.push(patch_part(c, &name, f.planes.get_mut(3..).unwrap_or_default(), v, "ref_plane")?);
    }
    if let Some(v) = p.get("ref_lines").filter(|v| !v.is_null()) {
        let mut lines: Vec<crate::family::RefLine> = serde_json::from_value(v.clone()).map_err(|e| field("ref_lines", e))?;
        crate::library::keep_parts(&mut f.lines, &mut lines);
        patches.lines_replaced = lines.len();
        f.lines = lines;
    }
    if let Some(v) = p.get("ref_line").filter(|v| !v.is_null()) {
        patches.lines_patched.push(patch_part(c, &name, &mut f.lines, v, "ref_line")?);
    }
    // The forms as they were: a sketch line a form no longer has takes its dimensions with it (F7b).
    let forms_were = f.forms.clone();
    if let Some(v) = p.get("forms").filter(|v| !v.is_null()) {
        let mut forms: Vec<crate::family::Form> = serde_json::from_value(v.clone()).map_err(|e| field("forms", e))?;
        crate::library::keep_parts(&mut f.forms, &mut forms);
        f.forms.iter().zip(forms.iter_mut()).for_each(|(o, n)| n.keep_lines(o));
        patches.forms_replaced = forms.len();
        f.forms = forms;
    }
    if let Some(v) = p.get("symbols").filter(|v| !v.is_null()) {
        let mut symbols: Vec<crate::family::Symbol> = serde_json::from_value(v.clone()).map_err(|e| field("symbols", e))?;
        crate::library::keep_parts(&mut f.symbols, &mut symbols);
        patches.symbols_replaced = symbols.len();
        f.symbols = symbols;
    }
    // One form or one symbol of the family, patched by its `id` or its `guid`: its fields merged over
    // what that one holds, a `null` taking one away, its place and its id and GUID kept. Whole lists,
    // `forms` and `symbols`, replace as they always have; these only touch the one they name.
    if let Some(v) = p.get("form").filter(|v| !v.is_null()) {
        let before = f.forms.clone();
        let id = patch_part(c, &name, &mut f.forms, v, "form")?;
        // Its sketch's lines given again (its corners, its axis) keep their ids and GUIDs by place.
        if let (Some(old), Some(new)) = (before.iter().find(|x| x.id == id), f.forms.iter_mut().find(|x| x.id == id)) {
            new.keep_lines(old);
        }
        patches.forms_patched.push(id);
    }
    if let Some(v) = p.get("symbol").filter(|v| !v.is_null()) {
        patches.symbols_patched.push(patch_part(c, &name, &mut f.symbols, v, "symbol")?);
    }
    patches.dimensions_dropped += f.forget_lines_gone(&forms_were);
    if let Some(list) = p.get("delete_form").and_then(Value::as_array) {
        for v in list {
            let at = part_at(c, &mut f.forms, v, "form", &name)?;
            let gone = f.forms.remove(at);
            // The dimensions measuring to it lose it, as Revit's do; a pivot pinned to its sketch goes (F7d).
            if !gone.guid.is_nil() {
                patches.dimensions_dropped += f.forget_reference(gone.guid);
                f.forget_pivots(gone.guid);
            }
            patches.forms_deleted.push(gone.id);
        }
    }
    // Its dimensions: the whole list replaced, one patched by its id or GUID (one given neither is added), some taken away.
    // A reporting parameter is one dimension's: a label that makes it two is refused, while one a file brings stays (it
    // warns, `reported_twice`).
    let twice_before = f.reported_twice();
    if let Some(v) = p.get("dimensions").filter(|v| !v.is_null()) {
        let mut dims: Vec<crate::family::FamilyDimension> = serde_json::from_value(v.clone()).map_err(|e| field("dimensions", e))?;
        crate::library::keep_parts(&mut f.dimensions, &mut dims);
        patches.dimensions_replaced = dims.len();
        f.dimensions = dims;
    }
    if let Some(v) = p.get("dimension").filter(|v| !v.is_null()) {
        if v.get("id").is_none() && v.get("guid").is_none() {
            let d: crate::family::FamilyDimension = serde_json::from_value(v.clone()).map_err(|e| field("dimension", e))?;
            f.dimensions.push(d);
        } else {
            patches.dimensions_patched.push(patch_part(c, &name, &mut f.dimensions, v, "dimension")?);
        }
    }
    if !loading {
        for (label, dims) in f.reported_twice() {
            let was = twice_before.iter().find(|(l, _)| *l == label).map_or(1, |(_, d)| d.len());
            if dims.len() > was {
                let (first, last) = (dims.first().map_or(0, |k| k + 1), dims.last().map_or(0, |k| k + 1));
                return Err(bad(
                    c,
                    format!("dimension {last}: dimension {first} reports `{label}` already; a reporting parameter is one dimension's"),
                ));
            }
        }
    }
    match p.get("delete_dimension") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                patches.dimensions_deleted.push(take_part(c, &name, &mut f.dimensions, v, "dimension")?);
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_dimension` is a list of ids or GUIDs, not {v}"))),
    }
    if let Some(list) = p.get("delete_symbol").and_then(Value::as_array) {
        for v in list {
            patches.symbols_deleted.push(take_part(c, &name, &mut f.symbols, v, "symbol")?);
        }
    }
    // Its nested families and instances, before the planes go, so one command can move an instance off a plane first.
    nested_edits(c, &name, &mut f, &p, &mut patches)?;
    // A plane or a line taken away, refused while a form or a line is drawn on it; after the forms, so one command can move
    // them off it first.
    for (key, planes) in [("delete_ref_line", false), ("delete_ref_plane", true)] {
        match p.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => {
                for v in list {
                    let gone = if planes {
                        not_datum(c, Some(v))?;
                        let at = part_at(c, f.planes.get_mut(3..).unwrap_or_default(), v, "ref_plane", &name)? + 3;
                        let gone = f.planes.remove(at).guid;
                        // The dimensions measuring to it lose it, as Revit's do.
                        patches.dimensions_dropped += f.forget_reference(gone);
                        gone
                    } else {
                        let at = part_at(c, &mut f.lines, v, "ref_line", &name)?;
                        f.lines.remove(at).guid
                    };
                    // A pivot pinned to it, or measured from it, goes with it (F7d).
                    f.forget_pivots(gone);
                    let what = if planes { "plane" } else { "line" };
                    let on = f.hosted_on(gone);
                    if !on.is_empty() {
                        return Err(bad(c, format!("{what} {} hosts {}; move them to another plane first", shown(v), on.join(", "))));
                    }
                    if planes {
                        patches.planes_deleted.push(shown(v));
                    } else {
                        patches.lines_deleted.push(shown(v));
                    }
                }
            }
            Some(v) => return Err(bad(c, format!("`{key}` is a list of ids or GUIDs, not {v}"))),
        }
    }
    // Hosts named by id are given by GUID; which plane defines the origin in each direction settled.
    f.resolve_hosts();
    f.settle_planes();
    // A dimension that measures to what the family hasn't: refused, unless the caller says to delete it (T14's Delete
    // Dimension(s)); a reload can't leave one behind unasked.
    let dangling = f.dangling_dimensions();
    if !dangling.is_empty() {
        match string(c, &p, "invalid_dimensions")?.as_deref() {
            Some("delete") => {
                for i in dangling.iter().rev() {
                    f.dimensions.remove(*i);
                }
                patches.dimensions_dropped += dangling.len();
            }
            None => {
                let named: Vec<String> = dangling.iter().map(|i| (i + 1).to_string()).collect();
                return Err(bad(
                    c,
                    format!(
                        "dimension {} {}: delete them (`invalid_dimensions`: \"delete\") or give the family back what they measure",
                        named.join(", "),
                        crate::family::constraints::INVALID_DIMENSIONS
                    ),
                ));
            }
            Some(other) => return Err(bad(c, format!("`invalid_dimensions` is \"delete\", not `{other}`"))),
        }
    }
    if let Some(v) = p.get("connectors").filter(|v| !v.is_null()) {
        let mut connectors: Vec<crate::family::Connector> = serde_json::from_value(v.clone()).map_err(|e| field("connectors", e))?;
        crate::library::keep_parts(&mut f.connectors, &mut connectors);
        f.connectors = connectors;
    }
    if let Some(op) = string(c, &p, "operation")? {
        f.operation = operation(c, &op)?;
    }
    // Which fixture or fitting it is; an empty one takes it away. `Family::check` says the kinds its category has.
    if let Some(kind) = string(c, &p, "kind")? {
        let kind = kind.trim();
        f.kind = (!kind.is_empty()).then(|| kind.to_string());
    }
    // The IFC class its components go out as, written as IFC writes it; `null` forgets it.
    match p.get("ifc") {
        None => {}
        Some(Value::Null) => f.ifc = None,
        Some(v) => {
            let class: crate::family::IfcClass = serde_json::from_value(v.clone()).map_err(|e| field("ifc", e))?;
            f.ifc = Some(class.written());
        }
    }
    // Its options, each given merged over what it holds; `null` takes one back to its default.
    if let Some(v) = p.get("options").filter(|v| !v.is_null()) {
        f.merge_options(v).map_err(|e| bad(c, e))?;
    }
    if let Some(v) = p.get("types").filter(|v| !v.is_null()) {
        let mut types = serde_json::to_value(&f.types).map_err(|e| bad(c, e))?;
        merge(&mut types, v);
        f.types = serde_json::from_value(types).map_err(|e| field("types", e))?;
    }
    // Renaming, checked before the model is touched: onto a name another family has, refused.
    let rename = match string(c, &p, "rename")? {
        Some(to) => {
            let to = to.trim().to_string();
            if to.is_empty() {
                return Err(bad(c, "`rename` needs a name"));
            }
            if to != name && s.model.families.contains_key(&to) {
                return Err(bad(c, format!("there's a family `{to}` already")));
            }
            Some(to)
        }
        None => None,
    };
    let to = rename.clone().unwrap_or_else(|| name.clone());
    // Every error of what it comes to, each addressed to what has it, and every warning of it.
    let (errors, mut warnings) = f.problems(&|m| s.model.materials.contains_key(m));
    warnings.extend(left_out);
    if !errors.is_empty() {
        // What it's worth knowing comes with what stops it: an author fixes both at once, and a
        // warning never hides behind the error that came first.
        let mut said: Vec<String> = errors.iter().map(|e| format!("family `{to}`: {e}")).collect();
        said.extend(warnings.iter().map(|w| format!("family `{to}`: warning: {w}")));
        return Err(said.join("\n"));
    }
    // A family loaded into the project (or given its nested families) brings its shared nested families: one the project hasn't is added, one it has
    // otherwise is kept or overwritten as `shared` answers (kept unasked). Every family of the project that nests a shared
    // family changed then takes the same definition of it.
    let mut shared_takes: Vec<(String, crate::family::Family)> = Vec::new();
    let bringing = ["nested", "nest"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null()));
    if loading || bringing {
        let project = &s.model.families;
        let has = |n: &str| if n == to { None } else { project.get(n).cloned() };
        let (takes, asked) = crate::family::nested::try_reconcile_shared(&mut f, &to, &has, &answers).map_err(|e| bad(c, e))?;
        shared_takes = takes;
        patches.shared_asked.extend(asked);
    }
    if f.shared {
        shared_takes.push((to.clone(), f.clone()));
    }
    let install = |m: &mut Model| -> Result<(), String> {
        if overwrite.is_some() {
            reload_parameter_names(m, &to, &f)?;
        }
        m.families.insert(to.clone(), f.clone());
        for (shared, definition) in &shared_takes {
            if *shared != to {
                reload_parameter_names(m, shared, definition)?;
                m.families.insert(shared.clone(), definition.clone());
            }
            for family in m.families.values_mut() {
                family.try_replace_shared(shared, definition)?;
            }
        }
        Ok(())
    };
    if dry {
        let shared_replacement =
            (loading || bringing) && shared_takes.iter().any(|(n, def)| s.model.families.get(n).is_some_and(|was| was != def));
        if overwrite.is_some() || shared_replacement {
            let mut preview = (*s.model).clone();
            install(&mut preview).map_err(|e| bad(c, e))?;
            preview.sync_library();
            preview.check().map_err(|e| bad(c, e))?;
        }
        let mut reply = family_reply(&to, &f, &warnings);
        reply["dry_run"] = json!(true);
        reply["ok"] = json!(true);
        reply["changes"] = family_changes(was.as_ref(), &f, &patches, rename.as_deref());
        reply["shared_conflicts"] = json!(patches.shared_asked);
        return Ok(reply);
    }
    let m = s.model_mut();
    for (from, to) in &patches.params_renamed {
        m.library.renamed(&LibKind::FamilyParameter, &format!("{name}: {from}"), &format!("{name}: {to}"));
    }
    for op in &patches.component_ops {
        op.apply(m);
    }
    if let Some(to) = rename {
        m.families.remove(&name);
        m.library.family_renamed(&name, &to);
        for e in m.elements.values_mut() {
            if let Some(f) = e.family_mut()
                && *f == name
            {
                f.clone_from(&to);
            }
        }
    }
    install(m).map_err(|e| bad(c, e))?;
    Ok(json!({"name": to, "family": f, "options": f.options_json(), "warnings": warnings, "deleted_dimensions": patches.dimensions_dropped,
        "shared_conflicts": patches.shared_asked, "shared_loaded": shared_takes.iter().map(|(n, _)| n).collect::<Vec<_>>()}))
}

/// A family as `family` reads it: what it is, each of its types' parameters worked out (formulas and
/// all), and what's worth knowing about it.
pub(super) fn family_reply(name: &str, f: &crate::family::Family, warnings: &[String]) -> Value {
    let values = f
        .types
        .keys()
        .filter_map(|t| f.values_in(t, &BTreeMap::new(), crate::family::DEFAULT_WALL).ok().map(|v| (t.clone(), v)))
        .map(|(t, v)| (t, Value::Object(v.iter().map(|(k, v)| (k.clone(), val(v))).collect())))
        .collect::<Map<String, Value>>();
    json!({"name": name, "family": f, "space": f.space(), "options": f.options_json(), "values": Value::Object(values),
        "warnings": warnings})
}

/// A parameter's value worked out, as JSON: a number, or a material's name.
pub(super) fn val(v: &crate::family::Val) -> Value {
    match v {
        crate::family::Val::Number(x) => json!(x),
        crate::family::Val::Text(t) => json!(t),
    }
}

/// A family's parameters by name, for what `dry_run` says changed.
pub(super) fn by_name(f: &crate::family::Family) -> BTreeMap<&str, &crate::family::Parameter> {
    f.parameters.iter().map(|q| (q.name.as_str(), q)).collect()
}

/// What a change comes to, worked out but not made: the parameters and types added, taken away and
/// changed; the forms and symbols the lists were replaced with, and those patched or deleted by
/// their id; and the new name, if the change renames the family.
pub(super) fn family_changes(
    was: Option<&crate::family::Family>,
    now: &crate::family::Family,
    patches: &Patches,
    rename: Option<&str>,
) -> Value {
    let (was_p, now_p) = (was.map(by_name).unwrap_or_default(), by_name(now));
    let words = |names: Vec<&str>| names.into_iter().map(str::to_string).collect::<Vec<_>>();
    let parameters = json!({
        "added": words(now_p.keys().copied().filter(|k| !was_p.contains_key(k)).collect()),
        "removed": words(was_p.keys().copied().filter(|k| !now_p.contains_key(k)).collect()),
        "changed": words(now_p.iter().filter(|(k, v)| was_p.get(*k).is_some_and(|w| w != *v)).map(|(k, _)| *k).collect()),
    });
    let types = json!({
        "added": now.types.keys().filter(|k| was.is_none_or(|w| !w.types.contains_key(*k))).cloned().collect::<Vec<_>>(),
        "removed": was.into_iter().flat_map(|w| w.types.keys().filter(|k| !now.types.contains_key(*k))).cloned().collect::<Vec<_>>(),
        "changed": now.types.iter().filter(|(k, v)| was.is_some_and(|w| w.types.get(*k).is_some_and(|o| o != *v))).map(|(k, _)| k.clone())
            .collect::<Vec<_>>(),
    });
    json!({
        "parameters": parameters,
        "types": types,
        "forms": {"replaced": patches.forms_replaced, "patched": patches.forms_patched, "deleted": patches.forms_deleted},
        "symbols": {"replaced": patches.symbols_replaced, "patched": patches.symbols_patched, "deleted": patches.symbols_deleted},
        "ref_planes": {"replaced": patches.planes_replaced, "patched": patches.planes_patched, "deleted": patches.planes_deleted},
        "ref_lines": {"replaced": patches.lines_replaced, "patched": patches.lines_patched, "deleted": patches.lines_deleted},
        "dimensions": {"replaced": patches.dimensions_replaced, "patched": patches.dimensions_patched, "deleted": patches.dimensions_deleted, "dropped": patches.dimensions_dropped},
        "rename": rename,
        "parameters_renamed": patches.params_renamed.iter().map(|(a, b)| json!({"from": a, "to": b})).collect::<Vec<_>>(),
        "component_values_changed": patches.component_ops.len(),
        "options": now.options_changed(was),
        "nested": {"loaded": patches.nested_loaded, "deleted": patches.nested_deleted},
        "nested_instances": {"replaced": patches.instances_replaced, "patched": patches.instances_patched,
            "added": patches.instances_added, "deleted": patches.instances_deleted},
        "deleted": false,
    })
}

/// One form or one symbol of the family, patched by its `id` or `guid`: the fields it's given are
/// merged over what that one holds, a `null` takes one away, and its place, its id and its GUID stay
/// as they are. `what` says which it is, for the messages: `form`, or `symbol`.
pub(super) fn patch_part<T>(c: &str, family: &str, parts: &mut [T], patch: &Value, what: &str) -> Result<Id, String>
where
    T: crate::library::HasPart + serde::Serialize + serde::de::DeserializeOwned,
{
    let Value::Object(map) = patch else {
        return Err(bad(c, format!("`{what}` must be {{id | guid, …the {what}'s fields}}, not {patch}")));
    };
    let key = map
        .get("id")
        .or_else(|| map.get("guid"))
        .filter(|v| !v.is_null())
        .ok_or_else(|| bad(c, format!("`{what}` needs the {what}'s `id` or `guid`")))?;
    let at = part_at(c, parts, key, what, family)?;
    let mut whole = serde_json::to_value(&parts[at]).map_err(|e| bad(c, e))?;
    let mut patch = patch.clone();
    if let Some(map) = patch.as_object_mut() {
        map.remove("id");
        map.remove("guid");
    }
    // A form given the `plane` shorthand is drawn on that datum, whatever host it had.
    if patch.get("plane").is_some_and(|v| !v.is_null())
        && let Some(map) = whole.as_object_mut()
    {
        map.remove("host");
    }
    // A form's sketch given again, in whole or by a shorthand (its `profile`, `circle` or `axis`): what it replaces goes.
    if let Some(Value::Array(lines)) = whole.get_mut("sketch") {
        let given = |k: &str| patch.get(k).is_some();
        let (all, profile, axis) = (given("sketch"), given("profile") || given("circle"), given("axis"));
        lines.retain(|l| {
            let is_axis = l.get("axis").and_then(Value::as_bool) == Some(true);
            !(all || (is_axis && axis) || (!is_axis && profile))
        });
    }
    merge(&mut whole, &patch);
    parts[at] = serde_json::from_value(whole).map_err(|e| bad(c, format!("{what} {} of family \"{family}\": {e}", shown(key))))?;
    let (id, _) = parts[at].ident();
    Ok(*id)
}

/// One form or one symbol of the family taken away, by its `id` or `guid`; the others keep their
/// places, their ids and their GUIDs.
pub(super) fn take_part<T>(c: &str, family: &str, parts: &mut Vec<T>, key: &Value, what: &str) -> Result<Id, String>
where
    T: crate::library::HasPart,
{
    let at = part_at(c, parts, key, what, family)?;
    let mut gone = parts.remove(at);
    let (id, _) = gone.ident();
    Ok(*id)
}

/// The place in `parts` of the one `key` names, by its id or its GUID.
pub(super) fn part_at<T: crate::library::HasPart>(
    c: &str,
    parts: &mut [T],
    key: &Value,
    what: &str,
    family: &str,
) -> Result<usize, String> {
    let wanted = serde_json::from_value::<Guid>(key.clone()).ok().filter(|g| !g.is_nil());
    let Some(wanted) = wanted else {
        return Err(bad(c, format!("`{what}` needs the {what}'s `id` or `guid`, not {key}")));
    };
    parts
        .iter_mut()
        .position(|part| {
            let (id, guid) = part.ident();
            *guid == wanted || wanted.pending() == Some(*id)
        })
        .ok_or_else(|| bad(c, format!("{what} {} is not of family \"{family}\"", shown(key))))
}

/// Refused where `key` names one of the datums every family holds, which are pinned.
pub(super) fn not_datum(c: &str, key: Option<&Value>) -> Result<(), String> {
    let g = key.and_then(|k| serde_json::from_value::<Guid>(k.clone()).ok());
    match crate::family::datums().into_iter().find(|d| Some(d.guid) == g) {
        Some(d) => Err(bad(c, format!("{} is a datum, pinned: it can't be moved, changed or deleted", d.name))),
        None => Ok(()),
    }
}

/// What a form or a symbol was named by, in a message: the id, or the GUID, as it was given.
pub(super) fn shown(key: &Value) -> String {
    match key {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

pub(super) fn symbol_set(s: &mut Session, p: &Value) -> R {
    use crate::symbol_set::{Names, SETS};
    let c = "symbol_set";
    let set = string(c, p, "set")?.ok_or_else(|| bad(c, format!("`set` is required: {}", SETS.join(", "))))?;
    if !SETS.contains(&set.as_str()) {
        return Err(bad(c, format!("no symbol set `{set}`: there is {}", SETS.join(", "))));
    }
    let names = match string(c, p, "names")? {
        Some(code) => Names::from_code(&code).ok_or_else(|| bad(c, format!("`names` is en, nl or fr, not `{code}`")))?,
        None => Names::of(s.model.language),
    };
    let m = s.model_mut();
    let (mut loaded, mut kept) = (Vec::new(), Vec::new());
    for (name, family) in crate::symbol_set::families(&set, names) {
        if m.families.contains_key(&name) {
            kept.push(name);
        } else {
            m.families.insert(name.clone(), family);
            loaded.push(name);
        }
    }
    Ok(json!({"set": set, "loaded": loaded, "kept": kept}))
}

/// The project's pictures, each its name and its size in pixels.
pub(super) fn images(m: &Model) -> Value {
    Value::Object(m.images.iter().map(|(id, p)| (id.clone(), json!({"name": p.name(), "size": [p.size().0, p.size().1]}))).collect())
}

/// A shared parameters file at `path` (`shared_parameters.rs`): read and listed, made, given a group or a parameter, a parameter
/// of it added to a family, or a family's shared parameters written to it. Only adding one to a family changes the project.
pub(super) fn shared_parameters(s: &mut Session, p: &Value) -> R {
    use crate::shared_parameters::{Definition, SharedFile};
    let c = "shared_parameters";
    const KEYS: &[&str] = &[
        "path",
        "action",
        "group",
        "name",
        "guid",
        "kind",
        "of",
        "description",
        "visible",
        "modifiable",
        "family",
        "instance",
        "under",
        "replace",
    ];
    only(c, p, KEYS)?;
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required: the shared parameters file"))?);
    let action = string(c, p, "action")?.unwrap_or_else(|| "list".into());
    let read = |path: &Path| SharedFile::read(path).map_err(|e| bad(c, e));
    let guid_param = || -> Result<Option<Guid>, String> {
        match string(c, p, "guid")? {
            None => Ok(None),
            Some(g) => Guid::parse(&g)
                .filter(|g| g.pending().is_none() && !g.is_nil())
                .map(Some)
                .ok_or_else(|| bad(c, format!("`guid` is a GUID, xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx, not `{g}`"))),
        }
    };
    let category = || -> Result<Option<crate::family::Category>, String> {
        match p.get("of") {
            v if absent(v) => Ok(None),
            Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|_| bad(c, format!("`of` is a family category, not {v}"))),
            None => Ok(None),
        }
    };
    // Which families of the project share each GUID.
    let holders = |m: &Model, g: Guid| -> Vec<String> {
        m.families.iter().filter(|(_, f)| f.parameters.iter().any(|q| q.shared == Some(g))).map(|(n, _)| n.clone()).collect()
    };
    match action.as_str() {
        "list" => {
            let file = read(&path)?;
            let groups: Vec<Value> = file
                .groups
                .iter()
                .map(|g| {
                    let parameters: Vec<Value> = file
                        .parameters
                        .iter()
                        .filter(|q| q.group == g.id)
                        .map(|q| {
                            let (kind, of) = q.kind().map_or((Value::Null, Value::Null), |(k, of)| (json!(k), json!(of)));
                            let mut v = json!({"guid": q.guid, "name": q.name, "kind": kind, "datatype": q.datatype,
                                "description": q.description, "visible": q.visible, "modifiable": q.modifiable, "line": q.line,
                                "families": holders(&s.model, q.guid)});
                            if !of.is_null() {
                                v["of"] = of;
                            }
                            v
                        })
                        .collect();
                    json!({"id": g.id, "name": g.name, "parameters": parameters})
                })
                .collect();
            Ok(json!({"path": path, "version": file.version, "groups": groups}))
        }
        "create" => {
            if path.exists() && !flag(c, p, "replace")? {
                return Err(bad(c, format!("{} is there already: `replace` it, or add to it", path.display())));
            }
            SharedFile::default().write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"created": path}))
        }
        "add_group" => {
            let group = string(c, p, "group")?.ok_or_else(|| bad(c, "`group` is required: the new group's name"))?;
            let mut file = read(&path)?;
            let id = file.add_group(&group).map_err(|e| bad(c, e))?;
            file.write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"group": group, "id": id, "path": path}))
        }
        "add" => {
            let group = string(c, p, "group")?.ok_or_else(|| bad(c, "`group` is required: the file's group it goes in"))?;
            let name = string(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required: the parameter's"))?;
            let kind: crate::family::Kind = match p.get("kind") {
                v if absent(v) => return Err(bad(c, "`kind` is required: what the parameter holds")),
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`kind` is none BIMCraft has: {v}")))?,
                None => return Err(bad(c, "`kind` is required")),
            };
            let of = category()?;
            if of.is_some() && kind != crate::family::Kind::FamilyType {
                return Err(bad(c, "`of` is for a family type parameter; leave it out"));
            }
            let description = string(c, p, "description")?.unwrap_or_default();
            let flag_or = |key: &str| match p.get(key) {
                v if absent(v) => Ok(true),
                Some(Value::Bool(b)) => Ok(*b),
                Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
                None => Ok(true),
            };
            let (visible, modifiable) = (flag_or("visible")?, flag_or("modifiable")?);
            let guid = guid_param()?.unwrap_or_else(Guid::new);
            let (datatype, data_category) = crate::shared_parameters::datatype(kind, of).map_err(|e| bad(c, format!("`{name}`: {e}")))?;
            let mut file = read(&path)?;
            let g = file
                .group(&group)
                .map(|g| g.id)
                .ok_or_else(|| bad(c, format!("the file has no group `{group}`: make it with `add_group`")))?;
            let def = Definition {
                guid,
                name: name.clone(),
                datatype,
                category: data_category,
                group: g,
                visible,
                description,
                modifiable,
                hide_when_no_value: false,
                line: 0,
            };
            file.add(def).map_err(|e| bad(c, e))?;
            file.write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"name": name, "guid": guid, "group": group, "kind": kind, "path": path}))
        }
        "load" => {
            let to = string(c, p, "family")?.ok_or_else(|| bad(c, "`family` is required: the family it goes into"))?;
            let guid = guid_param()?;
            let name = string(c, p, "name")?;
            let instance = flag(c, p, "instance")?;
            let under = match p.get("under") {
                v if absent(v) => None,
                Some(v) => Some(v.as_str().and_then(crate::family::Under::read).filter(|u| u.check("").is_ok()).ok_or_else(|| {
                    let groups: Vec<&str> = crate::family::Group::ALL.iter().map(|g| g.key()).collect();
                    bad(c, format!("`under` is one of {}, or a heading of its own on one line, not {v}", groups.join(", ")))
                })?),
                None => None,
            };
            let of = category()?;
            let file = read(&path)?;
            let def = match (guid, &name) {
                (Some(g), _) => {
                    file.parameters.iter().find(|q| q.guid == g).ok_or_else(|| bad(c, format!("the file has no parameter {g}")))?
                }
                (None, Some(n)) => {
                    let named: Vec<&Definition> = file.parameters.iter().filter(|q| q.name == *n).collect();
                    match named.as_slice() {
                        [one] => *one,
                        [] => return Err(bad(c, format!("the file has no parameter `{n}`"))),
                        many => {
                            let guids: Vec<String> = many.iter().map(|q| format!("{} (line {})", q.guid, q.line)).collect();
                            return Err(bad(
                                c,
                                format!("the file has `{n}` {} times: give its `guid`, one of {}", many.len(), guids.join(", ")),
                            ));
                        }
                    }
                }
                (None, None) => return Err(bad(c, "`name` or `guid` is required: the file's parameter to load")),
            };
            let (kind, file_of) = def.kind().map_err(|e| bad(c, e))?;
            let of = match (kind, file_of, of) {
                (crate::family::Kind::FamilyType, Some(f), _) => Some(f),
                (crate::family::Kind::FamilyType, None, Some(o)) => Some(o),
                (crate::family::Kind::FamilyType, None, None) => {
                    return Err(bad(
                        c,
                        format!(
                            "{}shared parameter `{}` is a family type of a category the file doesn't say one BIMCraft knows (`{}`): \
                             give `of`",
                            def.at(),
                            def.name,
                            def.category
                        ),
                    ));
                }
                (_, _, Some(_)) => return Err(bad(c, format!("`of` is for a family type parameter; `{}` is {}", def.name, kind.said()))),
                _ => None,
            };
            let f = s.model.families.get(&to).ok_or_else(|| bad(c, format!("there's no family `{to}`")))?;
            let said = format!("shared parameter `{}` ({}, line {} of {})", def.name, def.guid, def.line, path.display());
            if let Some(q) = f.parameters.iter().find(|q| q.name == def.name || q.shared == Some(def.guid)) {
                return Err(bad(
                    c,
                    match q.shared {
                        Some(g) if g == def.guid => format!("family `{to}` has {said} already, as `{}`", q.name),
                        _ => format!("family `{to}` has a parameter `{}` already; {said} can't be added beside it", q.name),
                    },
                ));
            }
            // What the project holds already: one GUID is one name and one kind, one name one GUID.
            for (n, other) in s.model.families.iter() {
                for q in other.parameters.iter() {
                    let Some(g) = q.shared else { continue };
                    if g == def.guid && q.name != def.name {
                        return Err(bad(
                            c,
                            format!("{said}: family `{n}` shares {g} as `{}`; one GUID is one name across the project", q.name),
                        ));
                    }
                    if g == def.guid && q.kind != kind {
                        return Err(bad(
                            c,
                            format!(
                                "{said} is {}: family `{n}` shares {g} as {}; one GUID is one kind across the project",
                                kind.said(),
                                q.kind.said()
                            ),
                        ));
                    }
                    if g != def.guid && q.name == def.name {
                        return Err(bad(
                            c,
                            format!("{said}: family `{n}` shares `{}` as {g}; one name is one GUID across the project", q.name),
                        ));
                    }
                }
            }
            let mut parameter = json!({"name": def.name, "kind": kind, "shared": def.guid, "instance": instance});
            if let Some(g) = under {
                parameter["group"] = json!(g);
            }
            if let Some(o) = of {
                parameter["of"] = json!(o);
            }
            let (name, guid) = (def.name.clone(), def.guid);
            let r = family(s, &json!({"name": to, "parameter": parameter}))?;
            Ok(json!({"family": to, "parameter": name, "guid": guid, "kind": kind, "instance": instance, "warnings": r["warnings"]}))
        }
        "export" => {
            let named = string(c, p, "family")?;
            let shared: Vec<(String, crate::family::Parameter)> = match &named {
                Some(n) => {
                    let f = s.model.families.get(n).ok_or_else(|| bad(c, format!("there's no family `{n}`")))?;
                    f.parameters.iter().filter(|q| q.shared.is_some()).map(|q| (n.clone(), q.clone())).collect()
                }
                None => s
                    .model
                    .families
                    .iter()
                    .flat_map(|(n, f)| f.parameters.iter().filter(|q| q.shared.is_some()).map(move |q| (n.clone(), q.clone())))
                    .collect(),
            };
            if shared.is_empty() {
                let whose = named.as_ref().map_or("the project's families have".to_string(), |n| format!("family `{n}` has"));
                return Err(bad(c, format!("{whose} no shared parameters to export")));
            }
            let group = string(c, p, "group")?.unwrap_or_else(|| named.clone().unwrap_or_else(|| "Exported Parameters".into()));
            let mut file = if path.exists() { read(&path)? } else { SharedFile::default() };
            let (mut added, mut kept) = (Vec::new(), Vec::new());
            let mut group_id = file.group(&group).map(|g| g.id);
            for (fam, q) in &shared {
                let Some(g) = q.shared else { continue };
                if added.contains(&q.name) {
                    continue;
                }
                if let Some(d) = file.parameters.iter().find(|d| d.guid == g) {
                    let same = d.name == q.name && d.kind().is_ok_and(|(k, _)| k == q.kind);
                    if !same {
                        return Err(bad(
                            c,
                            format!(
                                "{}the file holds {g} as `{}` ({}), which family `{fam}` holds as `{}` ({}): one GUID is one name and one kind",
                                d.at(),
                                d.name,
                                d.datatype,
                                q.name,
                                q.kind.said()
                            ),
                        ));
                    }
                    kept.push(q.name.clone());
                    continue;
                }
                if let Some(d) = file.parameters.iter().find(|d| d.name == q.name) {
                    return Err(bad(
                        c,
                        format!(
                            "{}the file holds `{}` as {}, which family `{fam}` shares as {g}: one name is one GUID",
                            d.at(),
                            d.name,
                            d.guid
                        ),
                    ));
                }
                let (datatype, data_category) = crate::shared_parameters::datatype(q.kind, q.of)
                    .map_err(|e| bad(c, format!("family `{fam}`: parameter `{}`: {e}", q.name)))?;
                let id = match group_id {
                    Some(id) => id,
                    None => {
                        let id = file.add_group(&group).map_err(|e| bad(c, e))?;
                        group_id = Some(id);
                        id
                    }
                };
                file.add(Definition {
                    guid: g,
                    name: q.name.clone(),
                    datatype,
                    category: data_category,
                    group: id,
                    visible: true,
                    description: String::new(),
                    modifiable: true,
                    hide_when_no_value: false,
                    line: 0,
                })
                .map_err(|e| bad(c, format!("family `{fam}`: {e}")))?;
                added.push(q.name.clone());
            }
            kept.sort();
            kept.dedup();
            if !added.is_empty() || !path.exists() {
                file.write(&path).map_err(|e| bad(c, e))?;
            }
            Ok(json!({"path": path, "group": group, "added": added, "kept": kept}))
        }
        other => Err(bad(c, format!("`action` is list, create, add_group, add, load or export, not `{other}`"))),
    }
}

pub(super) fn favorite(s: &mut Session, p: &Value) -> R {
    let c = "favorite";
    let action = string(c, p, "action")?.unwrap_or_else(|| "list".into());
    let kind = string(c, p, "kind")?.unwrap_or_else(|| "material".into());
    if !matches!(kind.as_str(), "material" | "family" | "title_block") {
        return Err(bad(c, format!("`kind` is material, family or title_block, not `{kind}`")));
    }
    let path = match string(c, p, "path")? {
        Some(path) => PathBuf::from(path),
        None => favorites::default_path().ok_or_else(|| bad(c, "there's no folder to keep favorites in here: give `path`"))?,
    };
    let mut kept = Favorites::read(&path).map_err(|e| bad(c, e))?;
    let clean = |n: String| Some(n.trim().to_string()).filter(|n| !n.is_empty());
    let name = string(c, p, "name")?.and_then(clean);
    let rename = string(c, p, "as")?.and_then(clean);
    let need = || name.clone().ok_or_else(|| bad(c, format!("`name` is required: the {kind}'s")));
    match action.as_str() {
        "list" => {
            let materials: Vec<Value> = kept
                .materials
                .iter()
                .map(|(n, e)| json!({"name": n, "color": e.material.color, "texture": e.material.texture.as_ref().map(|t| t.kind.name())}))
                .collect();
            let families: Vec<Value> = kept
                .families
                .iter()
                .map(|(n, e)| json!({"name": n, "category": e.family.category, "types": e.family.types.keys().collect::<Vec<_>>()}))
                .collect();
            let title_blocks: Vec<Value> = kept
                .title_blocks
                .iter()
                .map(|(n, e)| {
                    let t = &e.title_block;
                    json!({"name": n, "width": t.width, "height": t.height, "sizes": t.sizes, "logos": t.logos.len()})
                })
                .collect();
            Ok(json!({"path": path, "materials": materials, "families": families, "title_blocks": title_blocks}))
        }
        "save" => {
            let name = need()?;
            let kept_as = rename.unwrap_or_else(|| name.clone());
            match kind.as_str() {
                "material" => {
                    let entry = MaterialEntry::of(&s.model, &name).ok_or_else(|| bad(c, format!("the library has no `{name}`")))?;
                    kept.materials.insert(kept_as.clone(), entry);
                }
                "family" => {
                    let entry = FamilyEntry::of(&s.model, &name).ok_or_else(|| bad(c, format!("the project has no family `{name}`")))?;
                    kept.families.insert(kept_as.clone(), entry);
                }
                _ => {
                    let entry =
                        TitleBlockEntry::of(&s.model, &name).ok_or_else(|| bad(c, format!("the project has no title block `{name}`")))?;
                    kept.title_blocks.insert(kept_as.clone(), entry);
                }
            }
            kept.version = 1;
            kept.check().and_then(|()| kept.write(&path)).map_err(|e| bad(c, e))?;
            Ok(json!({"saved": kept_as, "kind": kind, "path": path}))
        }
        "delete" => {
            let name = need()?;
            let gone = match kind.as_str() {
                "material" => kept.materials.remove(&name).is_some(),
                "family" => kept.families.remove(&name).is_some(),
                _ => kept.title_blocks.remove(&name).is_some(),
            };
            if !gone {
                return Err(bad(c, format!("there's no favorite {} `{name}`", kind.replace('_', " "))));
            }
            kept.write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"deleted": name, "kind": kind}))
        }
        "load" => {
            let name = need()?;
            let as_name = rename.unwrap_or_else(|| name.clone());
            let replace = flag(c, p, "replace")?;
            let m = s.model_mut();
            if kind == "material" {
                let entry = kept.materials.get(&name).ok_or_else(|| bad(c, format!("there's no favorite material `{name}`")))?;
                if m.materials.contains_key(&as_name) && !replace {
                    return Err(bad(c, format!("the library has `{as_name}` already: load it `as` another name, or `replace` it")));
                }
                entry.bring_into(m, &as_name).map_err(|e| bad(c, e))?;
                prune_images(m);
            } else if kind == "title_block" {
                let entry = kept.title_blocks.get(&name).ok_or_else(|| bad(c, format!("there's no favorite title block `{name}`")))?;
                if m.title_blocks.contains_key(&as_name) && !replace {
                    return Err(bad(
                        c,
                        format!("the project has title block `{as_name}` already: load it `as` another name, or `replace` it"),
                    ));
                }
                entry.bring_into(m, &as_name).map_err(|e| bad(c, e))?;
                prune_images(m);
            } else {
                let entry = kept.families.get(&name).ok_or_else(|| bad(c, format!("there's no favorite family `{name}`")))?;
                if m.families.contains_key(&as_name) && !replace {
                    return Err(bad(c, format!("the project has family `{as_name}` already: load it `as` another name, or `replace` it")));
                }
                // The materials it's made of that the project hasn't come with it; the project's own of the same name stay.
                for (n, material) in &entry.materials {
                    if !m.materials.contains_key(n) {
                        material.bring_into(m, n).map_err(|e| bad(c, e))?;
                    }
                }
                m.families.insert(as_name.clone(), entry.family.clone());
                m.adopt_materials();
            }
            Ok(json!({"loaded": as_name, "kind": kind}))
        }
        other => Err(bad(c, format!("`action` is list, save, load or delete, not `{other}`"))),
    }
}

/// The families, each its category, its types and its parameters' names.
/// A connector, worked out, as JSON: an electrical one's load in VA in all and in each phase; a pipe one's domain, flow and
/// size; and, placed, where it is and the way it faces in the model.
pub(super) fn connector_json((c, at, direction): &crate::family::PlacedConnector) -> Value {
    let mut o = json!({"id": c.id, "guid": c.guid, "kind": c.kind});
    if !c.name.is_empty() {
        o["name"] = json!(c.name);
    }
    if c.kind.electrical() {
        for (k, v) in [
            ("system", json!(c.system)),
            ("poles", json!(c.poles)),
            ("voltage", json!(c.voltage)),
            ("load_va", json!(c.load_va)),
            ("load_va_by_phase", json!(c.load_va_by_phase)),
            ("power_factor", json!(c.power_factor)),
            ("classification", json!(c.classification)),
        ] {
            o[k] = v;
        }
    }
    if let Some(d) = c.domain {
        o["domain"] = json!(d);
    }
    if c.kind == crate::family::ConnectorKind::Pipe || c.flow != crate::family::Flow::Both {
        o["flow"] = json!(c.flow);
    }
    if let Some(x) = c.size {
        o["size"] = json!(x);
    }
    if let Some(p) = at {
        o["at"] = json!(p);
    }
    if let Some(d) = direction {
        o["direction"] = json!(d);
    }
    o
}

pub(super) fn families(m: &Model) -> Value {
    let all: Map<String, Value> = m
        .families
        .iter()
        .map(|(n, f)| {
            let parameters: Vec<&str> = f.parameters.iter().map(|p| p.name.as_str()).collect();
            (
                n.clone(),
                json!({
                    "category": f.category, "types": f.types.keys().collect::<Vec<_>>(), "parameters": parameters,
                    "connectors": f.connectors.iter().map(|c| {
                        let mut o = json!({"kind": c.kind});
                        if let Some(x) = c.system { o["system"] = json!(x); }
                        if let Some(x) = c.domain { o["domain"] = json!(x); }
                        if !c.name.is_empty() { o["name"] = json!(c.name); }
                        o
                    }).collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    Value::Object(all)
}

/// A family's parameters' values, worked out, as JSON.
pub(super) fn values_json(v: BTreeMap<String, crate::family::Val>) -> Value {
    Value::Object(
        v.into_iter()
            .map(|(k, v)| match v {
                crate::family::Val::Number(x) => (k, json!(x)),
                crate::family::Val::Text(t) => (k, json!(t)),
            })
            .collect::<Map<String, Value>>(),
    )
}

/// `"#rrggbb"`, or `[r, g, b]`, each 0 to 255.
pub(crate) fn colour(v: &Value) -> Option<[u8; 3]> {
    match v {
        Value::String(hex) => {
            let hex = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
            let byte = |i: usize| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok());
            Some([byte(0)?, byte(2)?, byte(4)?])
        }
        Value::Array(a) => match a.as_slice() {
            [r, g, b] => {
                let byte = |x: &Value| x.as_u64().and_then(|x| u8::try_from(x).ok());
                Some([byte(r)?, byte(g)?, byte(b)?])
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn edit_type(s: &mut Session, p: &Value) -> R {
    let c = "type";
    let cat = category(&string(c, p, "category")?.ok_or_else(|| bad(c, "`category` is required: wall, floor, ceiling, door or window"))?);
    let name = string(c, p, "name")?.filter(|n| !n.trim().is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    if p.get("clear_section").is_some() && !matches!(cat.as_str(), "conduit" | "cabletray") {
        return Err(bad(c, "`clear_section` is for a conduit or cable tray type"));
    }
    let (thickness, width, height, sill) = (num(c, p, "thickness")?, num(c, p, "width")?, num(c, p, "height")?, num(c, p, "sill")?);
    // A stair type's `profile` is its risers' (straight or slanted), not a steel section.
    if !matches!(cat.as_str(), "structuralcolumn" | "beam")
        && ["profile", "shape", "web", "flange", "radius"].iter().any(|key| !absent(p.get(key)) && !(cat == "stair" && *key == "profile"))
    {
        return Err(bad(c, "a steel section is for a structural column's or a beam's type"));
    }
    let need = |what: &str| bad(c, format!("a new {cat} type needs `{what}`"));
    let m = s.model_mut();
    let t = match cat.as_str() {
        "wall" => {
            let given = p.get("curtain").filter(|v| !v.is_null());
            let was = m.types.wall.get(&name).and_then(|t| t.curtain.clone());
            let t = if given.is_some() || was.is_some() {
                if thickness.is_some() || p.get("layers").is_some_and(|v| !v.is_null()) {
                    return Err(bad(
                        c,
                        "a curtain wall's thickness is worked out from its panels and mullions: it has no `thickness` or `layers` to give",
                    ));
                }
                let curtain = match given {
                    Some(v) => crate::curtain::from_params(m, v).map_err(|e| bad(c, e))?,
                    None => was.unwrap_or_default(),
                };
                let thickness = crate::curtain::envelope(m, &curtain).map_or(0.0, |(front, back)| front + back);
                WallType { thickness, layers: Vec::new(), curtain: Some(curtain), framing: None }
            } else {
                let (thickness, layers) =
                    layered(c, p, m.types.wall.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
                // Its framing type: given, or none (`null`), or as it was.
                let framing = match p.get("framing") {
                    None => m.types.wall.get(&name).and_then(|t| t.framing.clone()),
                    Some(Value::Null) => None,
                    Some(Value::String(f)) => {
                        if !m.types.framing.contains_key(f)
                            && let Some(preset) = crate::framing::preset(m, f)
                        {
                            m.types.framing.insert(f.clone(), preset);
                        }
                        Some(f.clone())
                    }
                    Some(_) => return Err(bad(c, "`framing` is a framing type's name, or null for none")),
                };
                WallType { thickness, layers, curtain: None, framing }
            };
            m.types.wall.insert(name.clone(), t.clone());
            if t.framing.is_some() {
                crate::framing::mark_framed(m, &name);
            }
            crate::framing::sync_wall_types(m);
            json!(m.types.wall.get(&name).cloned().unwrap_or(t))
        }
        "framingsystem" => {
            let old = m.types.framing_system.get(&name).cloned();
            let mut t = old.unwrap_or_default();
            if let Some(kind) = string(c, p, "kind")? {
                t.kind = SystemKind::parse(&kind).ok_or_else(|| {
                    let names: Vec<&str> = SystemKind::ALL.iter().map(|k| k.name()).collect();
                    bad(c, format!("`kind` is one of {}, got `{kind}`", names.join(", ")))
                })?;
            }
            for (key, slot) in [
                ("spacing", &mut t.spacing),
                ("thickness", &mut t.thickness),
                ("depth", &mut t.depth),
                ("header_height", &mut t.header_height),
            ] {
                if let Some(v) = num(c, p, key)? {
                    *slot = Some(v);
                }
            }
            if let Some(v) = num(c, p, "density")? {
                t.density = Some(v);
            }
            for (key, slot) in [("material", &mut t.material), ("direction", &mut t.direction), ("framing_type", &mut t.framing_type)] {
                if let Some(v) = string(c, p, key)? {
                    *slot = Some(v);
                }
            }
            if let Some(v) = p.get("sections").filter(|v| !v.is_null()) {
                t.sections = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`sections`: {e}")))?;
            }
            if t.framing_type.as_deref().unwrap_or("").trim().is_empty() {
                return Err(bad(
                    c,
                    "a Framing System type needs a Framing Rule (`framing_type`); make one with \
                     `type {category: \"framing\", name: ...}` or in Project Browser > Families > Framing Rules",
                ));
            }
            m.types.framing_system.insert(name.clone(), t.clone());
            json!(t)
        }
        "floor" => {
            let (thickness, layers) =
                layered(c, p, m.types.floor.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let framing = match p.get("framing") {
                None => m.types.floor.get(&name).and_then(|t| t.framing.clone()),
                Some(Value::Null) => None,
                Some(Value::String(f)) => {
                    if !m.types.framing.contains_key(f)
                        && let Some(preset) = crate::framing::preset(m, f)
                    {
                        m.types.framing.insert(f.clone(), preset);
                    }
                    Some(f.clone())
                }
                Some(_) => return Err(bad(c, "`framing` is a framing type's name, or null for none")),
            };
            let t = FloorType { thickness, layers: with_structure(thickness, layers), framing };
            m.types.floor.insert(name.clone(), t.clone());
            json!(t)
        }
        "toposolid" => {
            let (thickness, layers) =
                layered(c, p, m.types.toposolid.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let t = FloorType { thickness, layers, framing: None };
            m.types.toposolid.insert(name.clone(), t.clone());
            json!(t)
        }
        "door" | "window" => {
            let map = if cat == "door" { &mut m.types.door } else { &mut m.types.window };
            let old = map.get(&name).cloned();
            let op = match string(c, p, "operation")? {
                Some(name) => operation(c, &name)?,
                None => old.as_ref().and_then(|t| t.operation),
            };
            let t = OpeningType {
                width: width.or(old.as_ref().map(|t| t.width)).ok_or_else(|| need("width"))?,
                height: height.or(old.as_ref().map(|t| t.height)).ok_or_else(|| need("height"))?,
                sill: sill.or(old.as_ref().map(|t| t.sill)).unwrap_or(if cat == "window" { 900.0 } else { 0.0 }),
                operation: op,
            };
            map.insert(name.clone(), t);
            json!(t)
        }
        "column" | "structuralcolumn" | "footing" => {
            let types = match cat.as_str() {
                "structuralcolumn" => &mut m.types.structural_column,
                "footing" => &mut m.types.footing,
                _ => &mut m.types.column,
            };
            let old = types.get(&name).cloned();
            let section = steel(c, p, &cat, old.as_ref().and_then(|t| t.profile.as_ref()))?;
            let (width, depth) = section.size(width, num(c, p, "depth")?);
            let width = width.or(old.as_ref().map(|t| t.width)).ok_or_else(|| need("width"))?;
            let round = match section.round() {
                Some(r) => r,
                None => match p.get("round") {
                    v if absent(v) => old.as_ref().is_some_and(|t| t.round),
                    _ => flag(c, p, "round")?,
                },
            };
            let depth = if round { width } else { depth.or(old.as_ref().map(|t| t.depth)).unwrap_or(width) };
            let profile = section.profile(old.as_ref().map(|t| (t.width, t.depth)), (width, depth));
            let t = ColumnType { width, depth, round, profile };
            types.insert(name.clone(), t.clone());
            json!(t)
        }
        // A beam's or another run's: a section `width` across by `depth` deep, or round; made of a material.
        run if crate::model::RUN_CATEGORIES.contains(&run) => {
            let types = m.types.runs.entry(cat.clone()).or_default();
            let old = types.get(&name).cloned();
            let section = steel(c, p, &cat, old.as_ref().and_then(|t| t.profile.as_ref()))?;
            let (width, depth) = section.size(width, num(c, p, "depth")?);
            let width = width.or(old.as_ref().map(|t| t.width)).ok_or_else(|| need("width"))?;
            let round = match section.round() {
                Some(r) => r,
                None => match p.get("round") {
                    v if absent(v) => old.as_ref().is_some_and(|t| t.round),
                    _ => flag(c, p, "round")?,
                },
            };
            let depth = if round { width } else { depth.or(old.as_ref().map(|t| t.depth)).ok_or_else(|| need("depth"))? };
            // A section from the catalogue is steel unless it says.
            let steel_by_default = matches!(section, Steel::Catalogue(..)).then(|| steel_material(&m.language, &m.materials));
            let profile = section.profile(old.as_ref().map(|t| (t.width, t.depth)), (width, depth));
            let clear_section = match p.get("clear_section") {
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`clear_section`: {e}")))?,
                None => old.as_ref().and_then(|t| t.clear_section),
            };
            let material = string(c, p, "material")?.or(old.map(|t| t.material)).or(steel_by_default.flatten()).unwrap_or_default();
            let t = crate::model::RunType { width, depth, round, material, profile, clear_section };
            types.insert(name.clone(), t.clone());
            json!(t)
        }
        "roof" => {
            let (thickness, layers) = layered(c, p, m.types.roof.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let framing = match p.get("framing") {
                None => m.types.roof.get(&name).and_then(|t| t.framing.clone()),
                Some(Value::Null) => None,
                Some(Value::String(f)) => {
                    if !m.types.framing.contains_key(f)
                        && let Some(preset) = crate::framing::preset(m, f)
                    {
                        m.types.framing.insert(f.clone(), preset);
                    }
                    Some(f.clone())
                }
                Some(_) => return Err(bad(c, "`framing` is a framing type's name, or null for none")),
            };
            let t = RoofType { thickness, layers: with_structure(thickness, layers), framing };
            m.types.roof.insert(name.clone(), t.clone());
            json!(t)
        }
        "ramp" => {
            let old = m.types.ramp.get(&name).cloned().unwrap_or_default();
            let (thickness, layers) = layered(c, p, Some((old.thickness, old.layers.as_slice())), thickness, &need)?;
            let choice = |key: &str| p.get(key).filter(|v| !absent(Some(*v))).cloned();
            let t = crate::model::RampType {
                thickness,
                layers,
                solid: match p.get("solid") {
                    v if absent(v) => old.solid,
                    _ => flag(c, p, "solid")?,
                },
                material: string(c, p, "material")?.unwrap_or(old.material),
                plan: match choice("plan") {
                    None => old.plan,
                    Some(v) => {
                        let mut all = serde_json::to_value(old.plan).map_err(|e| bad(c, e))?;
                        merge(&mut all, &v);
                        serde_json::from_value(all)
                            .map_err(|e| bad(c, format!("`plan` is {{below, same, above}}, each as a stair type's: {e}")))?
                    }
                },
                line_visible: string(c, p, "line_visible")?.unwrap_or(old.line_visible),
                line_hidden: string(c, p, "line_hidden")?.unwrap_or(old.line_hidden),
                fill: string(c, p, "fill")?.unwrap_or(old.fill),
                arrow: match choice("arrow") {
                    None => old.arrow,
                    Some(v) => serde_json::from_value(v)
                        .map_err(|_| bad(c, "`arrow` is \"open\", \"filled\", \"hollow\", \"tick\" or \"none\""))?,
                },
                walk_start: match choice("walk_start") {
                    None => old.walk_start,
                    Some(v) => serde_json::from_value(v).map_err(|_| bad(c, "`walk_start` is \"none\", \"dot\" or \"circle\""))?,
                },
                cut_mark: match choice("cut_mark") {
                    None => old.cut_mark,
                    Some(v) => {
                        serde_json::from_value(v).map_err(|_| bad(c, "`cut_mark` is \"zigzag\", \"double\", \"straight\" or \"wave\""))?
                    }
                },
                walk_rounded: match p.get("walk_rounded") {
                    v if absent(v) => old.walk_rounded,
                    _ => flag(c, p, "walk_rounded")?,
                },
            };
            m.types.ramp.insert(name.clone(), t.clone());
            json!(t)
        }
        "stair" => {
            let old = m.types.stair.get(&name).cloned().unwrap_or_default();
            let part = |key: &str, was: f64| num(c, p, key).map(|v| v.unwrap_or(was));
            let t = crate::model::StairType {
                waist: part("waist", old.waist)?,
                tread_thickness: part("tread_thickness", old.tread_thickness)?,
                riser_thickness: part("riser_thickness", old.riser_thickness)?,
                nosing: part("nosing", old.nosing)?,
                stringer_width: part("stringer_width", old.stringer_width)?,
                stringer_depth: part("stringer_depth", old.stringer_depth)?,
                // Its rules and how it shows in plan: what is given is merged into what it has, null taking a rule off.
                rules: match p.get("rules") {
                    v if absent(v) => old.rules,
                    Some(v) if v.is_object() => {
                        let mut all = serde_json::to_value(old.rules).map_err(|e| bad(c, e))?;
                        merge(&mut all, v);
                        serde_json::from_value(all).map_err(|e| bad(c, format!("`rules` is {{riser_min, riser_max, going_min, going_max, step_min, step_max, ratio_min, ratio_max, sum_min, sum_max, pitch_min, pitch_max, landing_min, walk_offset_min}}, each a number or null: {e}")))?
                    }
                    _ => return Err(bad(c, "`rules` is the rules to set, by name: {riser_max: 180, pitch_max: null, …}")),
                },
                plan: match p.get("plan") {
                    v if absent(v) => old.plan,
                    Some(v) if v.is_object() => {
                        let mut all = serde_json::to_value(old.plan).map_err(|e| bad(c, e))?;
                        merge(&mut all, v);
                        serde_json::from_value(all).map_err(|e| bad(c, format!("`plan` is {{below, same, above}}, each break_visible_hidden, no_break_visible, below_visible, above_visible, no_break_hidden, above_hidden, below_hidden, break_all_visible, break_hidden_visible or not_shown: {e}")))?
                    }
                    _ => return Err(bad(c, "`plan` is how it shows on each plan: {below, same, above}")),
                },
                numbers: match p.get("numbers") {
                    v if absent(v) => old.numbers,
                    _ => flag(c, p, "numbers")?,
                },
                line_visible: string(c, p, "line_visible")?.unwrap_or(old.line_visible),
                line_hidden: string(c, p, "line_hidden")?.unwrap_or(old.line_hidden),
                fill: string(c, p, "fill")?.unwrap_or(old.fill),
                profile: match p.get("profile") {
                    v if absent(v) => old.profile,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`profile` is \"square\" or \"slanted\" (the riser leaning back by the `nosing`)"))?,
                    None => old.profile,
                },
                start_tread: match p.get("start_tread") {
                    v if absent(v) => old.start_tread,
                    _ => flag(c, p, "start_tread")?,
                },
                end_tread: match p.get("end_tread") {
                    v if absent(v) => old.end_tread,
                    _ => flag(c, p, "end_tread")?,
                },
                carriage_width: part("carriage_width", old.carriage_width)?,
                carriage_depth: part("carriage_depth", old.carriage_depth)?,
                post: part("post", old.post)?,
                material: string(c, p, "material")?.unwrap_or(old.material),
                tread_cover: part("tread_cover", old.tread_cover)?,
                riser_cover: part("riser_cover", old.riser_cover)?,
                cover_nosing: part("cover_nosing", old.cover_nosing)?,
                cover_side: part("cover_side", old.cover_side)?,
                cover_material: string(c, p, "cover_material")?.unwrap_or(old.cover_material),
                construction: match p.get("construction") {
                    v if absent(v) => old.construction,
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| {
                        bad(c, "`construction` is \"monolithic\", \"stringers\", \"carriage\" (one stringer down the middle) or \"treads\" (treads fixed in a wall)")
                    })?),
                    None => old.construction,
                },
                landing_stringers: match p.get("landing_stringers") {
                    v if absent(v) => old.landing_stringers,
                    _ => flag(c, p, "landing_stringers")?,
                },
                finish_profile: match p.get("finish_profile") {
                    v if absent(v) => old.finish_profile,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`finish_profile` is \"square\", \"rounded\", \"chamfered\" or \"bullnose\""))?,
                    None => old.finish_profile,
                },
                arrow: match p.get("arrow") {
                    v if absent(v) => old.arrow,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`arrow` is \"open\", \"filled\", \"hollow\", \"tick\" or \"none\""))?,
                    None => old.arrow,
                },
                walk_start: match p.get("walk_start") {
                    v if absent(v) => old.walk_start,
                    Some(v) => {
                        serde_json::from_value(v.clone()).map_err(|_| bad(c, "`walk_start` is \"none\", \"dot\" or \"circle\""))?
                    }
                    None => old.walk_start,
                },
                walk_rounded: match p.get("walk_rounded") {
                    v if absent(v) => old.walk_rounded,
                    _ => flag(c, p, "walk_rounded")?,
                },
                cut_mark: match p.get("cut_mark") {
                    v if absent(v) => old.cut_mark,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`cut_mark` is \"zigzag\", \"double\", \"straight\" or \"wave\""))?,
                    None => old.cut_mark,
                },
            };
            m.types.stair.insert(name.clone(), t.clone());
            json!(t)
        }
        // A railing type: its rails, posts and balusters, and panel, each list given whole (`[]` or null, none); or the
        // older kind's height and baluster spacing. With rails, its height is the top of the highest.
        "railing" => {
            let old = m.types.railing.get(&name).cloned().unwrap_or_default();
            fn part<T: serde::de::DeserializeOwned + Default>(c: &str, p: &Value, key: &str, old: T, shape: &str) -> Result<T, String> {
                match p.get(key) {
                    None => Ok(old),
                    Some(Value::Null) => Ok(T::default()),
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`{key}` is {shape}: {e}"))),
                }
            }
            let rails = part(
                c,
                p,
                "rails",
                old.rails,
                "[{name, shape?: rectangle|circle, width, depth?, height, offset?, material?, bend?, corner?, extend_start?, extend_end?, params?}, …]",
            )?;
            let posts = part(
                c,
                p,
                "posts",
                old.posts,
                "[{name, kind?: post|baluster, shape?, width, depth?, spacing, steps?, skip_ends?, skip_landings?, flight_ends?, justify?, shift?, single?, bottom?: rail, bottom_offset?, top?: rail, top_offset?, offset?, material?, params?}, …]",
            )?;
            let panel =
                part(c, p, "panel", old.panel, "{thickness, offset?, bottom?, top?: rail, top_gap?, side_gap?, material?, params?}")?;
            let height = height.or((old.height > 0.0).then_some(old.height));
            let mut t = RailingType {
                height: height.unwrap_or(0.0),
                spacing: num(c, p, "spacing")?.unwrap_or(old.spacing),
                rails,
                posts,
                panel,
                transition: part(c, p, "transition", old.transition, "\"continuous\", \"gooseneck\" or \"separate\"")?,
                extra: num(c, p, "extra")?.unwrap_or(old.extra),
                extension: num(c, p, "extension")?.unwrap_or(old.extension),
                plan: part(c, p, "plan", old.plan, "{below?, same?, above?}, each a way a stair shows in plan")?,
                line_visible: string(c, p, "line_visible")?.unwrap_or(old.line_visible),
                line_hidden: string(c, p, "line_hidden")?.unwrap_or(old.line_hidden),
            };
            if !t.rails.is_empty() {
                t.height = crate::railings::height(&t);
            } else if height.is_none() {
                return Err(need("height"));
            }
            m.types.railing.insert(name.clone(), t.clone());
            json!(t)
        }
        // A room type: the floor and the ceiling its rooms have of their own (`null`, none), and how far from their level.
        "room" => {
            let mut t = m.types.room.get(&name).cloned().unwrap_or_default();
            for (key, types, of) in [("floor", m.type_names("floor"), &mut t.floor), ("ceiling", m.type_names("ceiling"), &mut t.ceiling)] {
                match p.get(key) {
                    None => {}
                    Some(Value::Null) => *of = None,
                    Some(Value::String(n)) if types.contains(&n.as_str()) => *of = Some(n.clone()),
                    Some(v) => {
                        return Err(bad(
                            c,
                            format!("`{key}` is a {key} type of the project ({}) or null for none, not {v}", types.join(", ")),
                        ));
                    }
                }
            }
            // The colour its rooms are filled with on plans: red, green and blue, or null for no fill.
            if let Some(v) = p.get("colour") {
                t.colour = serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, format!("`colour` is [red, green, blue], each 0 to 255, or null for no fill, not {v}")))?;
            }
            t.floor_offset = num(c, p, "floor_offset")?.unwrap_or(t.floor_offset);
            t.ceiling_offset = num(c, p, "ceiling_offset")?.unwrap_or(t.ceiling_offset);
            m.types.room.insert(name.clone(), t.clone());
            json!(t)
        }
        "curtainpanel" => {
            let old = m.types.curtain_panel.get(&name).cloned();
            let t = crate::curtain::CurtainPanelType {
                thickness: thickness.or(old.as_ref().map(|t| t.thickness)).ok_or_else(|| need("thickness"))?,
                material: string(c, p, "material")?.or(old.as_ref().map(|t| t.material.clone())).unwrap_or_default(),
                offset: num(c, p, "offset")?.or(old.as_ref().map(|t| t.offset)).unwrap_or(0.0),
            };
            m.types.curtain_panel.insert(name.clone(), t.clone());
            json!(t)
        }
        "mullion" | "cornermullion" => {
            let corner = cat == "cornermullion";
            let old = if corner { m.types.corner_mullion.get(&name).cloned() } else { m.types.mullion.get(&name).cloned() };
            let t = crate::curtain::MullionType {
                profile: crate::curtain::MullionProfile::Rectangular {
                    width: width.or(old.as_ref().map(|t| t.width())).ok_or_else(|| need("width"))?,
                    depth: num(c, p, "depth")?.or(old.as_ref().map(|t| t.depth())).ok_or_else(|| need("depth"))?,
                },
                offset_x: num(c, p, "offset_x")?.or(old.as_ref().map(|t| t.offset_x)).unwrap_or(0.0),
                offset_y: num(c, p, "offset_y")?.or(old.as_ref().map(|t| t.offset_y)).unwrap_or(0.0),
                material: string(c, p, "material")?.or(old.as_ref().map(|t| t.material.clone())).unwrap_or_default(),
                rotation: num(c, p, "rotation")?.or(old.as_ref().map(|t| t.rotation)).unwrap_or(0.0),
                auto_rotation: if absent(p.get("auto_rotation")) {
                    old.as_ref().is_some_and(|t| t.auto_rotation)
                } else {
                    flag(c, p, "auto_rotation")?
                },
            };
            let family = if corner { &mut m.types.corner_mullion } else { &mut m.types.mullion };
            family.insert(name.clone(), t.clone());
            json!(t)
        }
        "ceiling" => {
            let old = m.types.ceiling.get(&name).cloned();
            let (thickness, layers) = layered(c, p, old.as_ref().map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let t = CeilingType { thickness, grid: num(c, p, "grid")?.or(old.as_ref().map(|t| t.grid)).unwrap_or(0.0), layers };
            m.types.ceiling.insert(name.clone(), t.clone());
            json!(t)
        }
        // A framing type: the fields given, over the type's own (a new one's, the defaults).
        "framing" => {
            let mut v = json!(m.types.framing.get(&name).cloned().unwrap_or_default());
            for (k, val) in p.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "category" | "name")) {
                v[k] = val.clone();
            }
            let t: crate::framing::FramingType = serde_json::from_value(v).map_err(|e| bad(c, format!("a framing type: {e}")))?;
            m.types.framing.insert(name.clone(), t.clone());
            // The wall types framed with it: their framed layer as deep as it.
            crate::framing::sync_wall_types(m);
            json!(t)
        }
        other => {
            return Err(bad(
                c,
                format!(
                    "`{other}` has no types; use wall, floor, ceiling, door, window, column, structural column, footing, beam, \
                     strip footing, pipe, conduit, cable tray, wire, down conductor, earthing conductor, cable, roof, railing, room, \
                     curtain panel, mullion, corner mullion or framing"
                ),
            ));
        }
    };
    Ok(json!({"category": cat, "name": name, "type": t}))
}

/// What `type`'s params say of a structural type's steel section (`profiles.rs`).
pub(super) enum Steel {
    /// Nothing but, perhaps, plates: it keeps the section it has, those plates changed.
    Unsaid(Option<crate::model::Profile>),
    /// `shape: rectangle`: none, a plain rectangle (or round).
    Plain(bool),
    /// `profile`: one of the catalogue's, its width and depth with it.
    Catalogue(f64, f64, crate::model::Profile),
    /// `shape` and its plates.
    Shape(crate::model::Profile),
}

impl Steel {
    /// The width and depth the type takes: the catalogue's, else those given.
    fn size(&self, width: Option<f64>, depth: Option<f64>) -> (Option<f64>, Option<f64>) {
        match self {
            Steel::Catalogue(w, d, _) => (Some(*w), Some(*d)),
            _ => (width, depth),
        }
    }

    /// Whether the section makes the type round (a pipe) or not; none when it says nothing.
    fn round(&self) -> Option<bool> {
        match self {
            Steel::Unsaid(_) => None,
            Steel::Plain(round) => Some(*round),
            Steel::Catalogue(..) => Some(false),
            Steel::Shape(p) => Some(p.shape == crate::profiles::Shape::Chs),
        }
    }

    /// The type's section once its size is `now` (it was `was`): a catalogue's name stays only while its size does.
    fn profile(self, was: Option<(f64, f64)>, now: (f64, f64)) -> Option<crate::model::Profile> {
        match self {
            Steel::Unsaid(Some(mut p)) => {
                if was != Some(now) {
                    p.name.clear();
                }
                Some(p)
            }
            Steel::Unsaid(None) | Steel::Plain(_) => None,
            Steel::Catalogue(_, _, p) | Steel::Shape(p) => Some(p),
        }
    }
}

/// The library's steel, `Metal` in the project's language, if it has it: what a section of the catalogue is made of.
pub(super) fn steel_material(language: &Language, materials: &BTreeMap<String, crate::model::Material>) -> Option<String> {
    Some(language.word("Metal").to_string()).filter(|x| materials.contains_key(x))
}

/// A structural column's or a beam's steel section from `type`'s params, over the one it has (`old`): `profile` names one of
/// the catalogue's, `shape` makes one with its plates (`web`, `flange`, `thickness`, `radius`) and whether it is `turned`,
/// `shape: rectangle` takes it away; plates and `turned` alone change the one it has.
pub(super) fn steel(c: &str, p: &Value, cat: &str, old: Option<&crate::model::Profile>) -> Result<Steel, String> {
    use crate::profiles::{Shape, catalogue};
    let plates = ["web", "flange", "thickness", "radius"];
    let said = |k: &str| !absent(p.get(k));
    if !matches!(cat, "structuralcolumn" | "beam") {
        if said("profile") || said("shape") || said("turned") {
            return Err(bad(
                c,
                format!("a steel section (`profile`, `shape`, `turned`) is for a structural column's or a beam's type, not a {cat}'s"),
            ));
        }
        return Ok(Steel::Unsaid(None));
    }
    let plate = |k: &str| -> Result<Option<f64>, String> {
        match num(c, p, k)? {
            Some(x) if x < 0.0 => Err(bad(c, format!("`{k}` must be a length of 0 or more, got {x}"))),
            x => Ok(x),
        }
    };
    if let Some(name) = string(c, p, "profile")? {
        if said("shape") || said("turned") || plates.iter().any(|k| said(k)) {
            return Err(bad(c, "`profile` names a section of the catalogue: give it alone, or `shape` and its plates"));
        }
        let (w, d, profile) = catalogue(&name).ok_or_else(|| {
            bad(
                c,
                format!("`{name}` isn't in the catalogue (IPE 80 to 600, HEA and HEB 100 to 600); give `shape` and its plates to make it"),
            )
        })?;
        return Ok(Steel::Catalogue(w, d, profile));
    }
    let shape = match string(c, p, "shape")? {
        None => None,
        Some(w) if matches!(w.trim().to_lowercase().as_str(), "rectangle" | "rectangular" | "none" | "round") => {
            if let Some(k) = plates.iter().chain(&["turned"]).find(|k| said(k)) {
                return Err(bad(c, format!("a {w} section has no `{k}`; give `shape` I, U, L, T, RHS or CHS")));
            }
            return Ok(Steel::Plain(w.trim().eq_ignore_ascii_case("round")));
        }
        Some(w) => Some(Shape::parse(&w).ok_or_else(|| bad(c, format!("`shape` is I, U, L, T, RHS, CHS or rectangle, not `{w}`")))?),
    };
    let base = match (shape, old) {
        (Some(shape), _) => {
            crate::model::Profile { shape, name: String::new(), web: 0.0, flange: 0.0, thickness: 0.0, radius: 0.0, turned: false }
        }
        (None, Some(o)) => o.clone(),
        (None, None) => {
            if let Some(k) = plates.iter().chain(&["turned"]).find(|k| said(k)) {
                return Err(bad(c, format!("`{k}` is a steel section's: give `shape` (I, U, L, T, RHS or CHS) or `profile`")));
            }
            return Ok(Steel::Unsaid(None));
        }
    };
    let takes: &[&str] = match base.shape {
        Shape::I | Shape::U | Shape::T => &["web", "flange", "radius"],
        Shape::L => &["thickness", "radius"],
        Shape::Rhs | Shape::Chs => &["thickness"],
    };
    if let Some(k) = plates.iter().find(|k| said(k) && !takes.contains(k)) {
        let list: Vec<String> = takes.iter().map(|t| format!("`{t}`")).collect();
        return Err(bad(c, format!("a {} section takes {}, not `{k}`", base.shape.word(), list.join(", "))));
    }
    let changed = plates.iter().any(|k| said(k));
    let mut profile = base;
    profile.web = plate("web")?.unwrap_or(profile.web);
    profile.flange = plate("flange")?.unwrap_or(profile.flange);
    profile.thickness = plate("thickness")?.unwrap_or(profile.thickness);
    profile.radius = plate("radius")?.unwrap_or(profile.radius);
    if said("turned") {
        profile.turned = flag(c, p, "turned")?;
    }
    Ok(match shape {
        Some(_) => Steel::Shape(profile),
        None => {
            if changed {
                profile.name.clear();
            }
            Steel::Unsaid(Some(profile))
        }
    })
}

/// A layered type's thickness and layers from `type`'s params, over the one named that way already
/// (`old`). With layers, it's as thick as they are; a new thickness alone goes to its first
/// structure layer (else its thickest).
/// A floor's or a roof's layers, with a real structure layer when it holds only a thickness: `frame` and the layer table see
/// the same type.
pub(super) fn with_structure(thickness: f64, mut layers: Vec<Layer>) -> Vec<Layer> {
    if layers.is_empty() {
        layers.push(Layer { thickness, ..Layer::default() });
    }
    layers
}

pub(super) fn layered(
    c: &str,
    p: &Value,
    old: Option<(f64, &[Layer])>,
    thickness: Option<f64>,
    need: &dyn Fn(&str) -> String,
) -> Result<(f64, Vec<Layer>), String> {
    let layers: Option<Vec<Layer>> = match p.get("layers") {
        v if absent(v) => None,
        Some(v @ Value::Array(a)) if a.len() <= crate::model::MAX_LAYERS => {
            Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`layers`: {e}")))?)
        }
        Some(_) => return Err(bad(c, format!("`layers` is a list of at most {} layers", crate::model::MAX_LAYERS))),
        None => None,
    };
    // Each layer at a place it had keeps its id and GUID.
    let layers = layers.map(|mut new| {
        crate::library::keep_parts(&mut old.map(|(_, l)| l.to_vec()).unwrap_or_default(), &mut new);
        new
    });
    match (layers, thickness) {
        (Some(layers), given) if !layers.is_empty() => {
            let sum: f64 = layers.iter().map(|l| l.thickness).sum();
            if let Some(t) = given.filter(|t| (t - sum).abs() > 1e-6) {
                return Err(bad(c, format!("its layers add up to {sum} mm, not the {t} mm given")));
            }
            Ok((sum, layers))
        }
        (Some(_), None) => Err(need("thickness")),
        (Some(_), Some(t)) => Ok((t, Vec::new())),
        (None, Some(t)) => {
            let mut layers = old.map(|(_, l)| l.to_vec()).unwrap_or_default();
            if let Some((was, _)) = old.filter(|(_, l)| !l.is_empty()) {
                let core = layers.iter().position(|l| l.function == crate::model::Function::Structure);
                let k = core.or_else(|| (0..layers.len()).max_by(|a, b| layers[*a].thickness.total_cmp(&layers[*b].thickness)));
                if let Some(l) = k.and_then(|k| layers.get_mut(k)) {
                    l.thickness += t - was;
                    if l.thickness <= 0.0 {
                        return Err(bad(c, format!("at {t} mm its structure would be {} mm thick; change its layers", l.thickness)));
                    }
                }
            }
            Ok((t, layers))
        }
        (None, None) => old.map(|(t, l)| (t, l.to_vec())).ok_or_else(|| need("thickness")),
    }
}

/// The fields that put an element where it is, which `modify` does not change on a pinned element: the desktop's
/// temporary dimensions, level and shape grips and sketch boundaries all go through it. A new placing field goes here.
pub(super) const PLACED_BY: &[&str] = &[
    "start",
    "end",
    "at",
    "point",
    "offset",
    "elevation",
    "extent",
    "location",
    "arc",
    "angle",
    "mirrored",
    "host",
    "refs",
    "arrow",
    "gables",
    "slope",
    "boundary",
    "sketch",
    "crop",
    "region",
    "view",
    "sheet",
    "work_plane",
    "section_box",
    "pattern_origin",
    "pattern_angle",
    "join",
    "attach_top",
    "attach_base",
    "base_offset",
    "top_offset",
    "limit_offset",
    "upper_limit",
    "flip_facing",
    "flip_hand",
    "slanted",
    "slant",
    "level",
    "top_level",
    "view_range",
    "graphics",
    "scale",
    "detail",
    "style",
    "visual_style",
    "depth",
    "curve",
    "path",
    "leader",
    "justification",
    "extrusion",
    "parent",
];

/// What a floor or a ceiling that follows a room has from the room: `modify` leaves them alone.
pub(super) const FOLLOWED: [&str; 6] = ["boundary", "openings", "sketch", "offset", "level", "type"];

/// Why a floor or a ceiling that follows a room can't be changed that way, and what to do first.
pub(super) fn connected(m: &Model, id: Id, part: crate::model::Part, room: Id, why: &str) -> String {
    let name = match m.elements.get(room) {
        Some(Element::Room(r)) => format!("{} {}", r.number, r.name),
        _ => String::new(),
    };
    format!(
        "{} {id} is connected to room {room} ({}): {why}; disconnect it first (`room_finish {{id: {id}, action: disconnect}}`), \
         or change the room's type",
        part.name(),
        name.trim()
    )
}

pub(super) fn room_finish(s: &mut Session, p: &Value) -> R {
    use crate::model::{Finish, Part};
    let c = "room_finish";
    only(c, p, &["id", "part", "action"])?;
    let m = &s.model;
    let id =
        id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a room or its floor or ceiling, is required"))?;
    let part = match choice(c, p, "part", &["floor", "ceiling", ""], "")? {
        "floor" => Some(Part::Floor),
        "ceiling" => Some(Part::Ceiling),
        _ => None,
    };
    // A floor or a ceiling names its room, and which of the two it is.
    let (room, part) = match (m.elements.get(id), m.finish_of(id), part) {
        (Some(Element::Room(_)), _, Some(part)) => (id, part),
        (Some(Element::Room(_)), _, None) => return Err(bad(c, "`part` is required with a room: floor or ceiling")),
        (_, Some((room, own)), given) if given.is_none_or(|g| g == own) => (room, own),
        (_, Some((_, own)), _) => return Err(bad(c, format!("{id} is its room's {}", own.name()))),
        _ => return Err(bad(c, format!("{id} is not a room, nor a floor or a ceiling connected to one"))),
    };
    let Some(Element::Room(r)) = m.elements.get(room) else { return Err(bad(c, format!("no room {room}"))) };
    let wanted = m.types.room.get(&r.type_name).and_then(|t| t.finish(part)).is_some();
    let now = r.finish(part);
    let then = match (choice(c, p, "action", &["disconnect", "regenerate", ""], "")?, now) {
        ("disconnect", Finish::Connected(_)) => Finish::Disconnected,
        ("disconnect", _) => return Err(bad(c, format!("room {room} has no {} connected to it", part.name()))),
        ("regenerate", Finish::Disconnected) if wanted => Finish::None,
        ("regenerate", Finish::Disconnected) => {
            return Err(bad(c, format!("room {room}'s type `{}` has no {} to make", r.type_name, part.name())));
        }
        ("regenerate", Finish::Connected(g)) => {
            return Err(bad(c, format!("room {room} has its {} already ({}); disconnect it first", part.name(), m.shown(g))));
        }
        ("regenerate", Finish::None) if wanted => {
            return Err(bad(
                c,
                format!("room {room} isn't enclosed, so it has no {} yet: it is made when walls close round it", part.name()),
            ));
        }
        ("regenerate", Finish::None) => return Err(bad(c, format!("room {room}'s type `{}` has no {}", r.type_name, part.name()))),
        _ => return Err(bad(c, "`action` is required: disconnect or regenerate")),
    };
    let was = now.connected().and_then(|g| m.elements.id(g));
    if let Some(Element::Room(r)) = s.model_mut().elements.get_mut(room) {
        *r.finish_mut(part) = then;
    }
    Ok(
        json!({"room": room, "part": part.name(), "was": was, "state": if then == Finish::Disconnected { "disconnected" } else { "regenerating" }}),
    )
}

pub(super) fn pick_new_host(s: &mut Session, p: &Value) -> R {
    let c = "pick_new_host";
    only(c, p, &["id", "wall", "offset"])?;
    if s.editing_group().is_some() {
        return Err(bad(c, "Pick New Host is unavailable while editing a group; finish or cancel Edit Group first"));
    }
    let required = |key| p.get(key).ok_or_else(|| bad(c, format!("`{key}` is required")));
    let id = element_id(c, &s.model, required("id")?)?;
    let wall = element_id(c, &s.model, required("wall")?)?;
    let offset = num(c, p, "offset")?.ok_or_else(|| bad(c, "`offset` in mm from the target wall's start is required"))?;
    crate::rehost::target(&s.model, id, wall).map_err(|e| bad(c, e))?;
    let host = s.model.guid(wall);
    modify(s, &json!({"id": id, "host": host, "offset": offset}))
}

pub(super) fn modify(s: &mut Session, p: &Value) -> R {
    let c = "modify";
    let fields = p.as_object().ok_or_else(|| bad(c, "params must be {id | ids, …fields}"))?;
    let roof_mode = string(c, p, "roof_slope_mode")?;
    if roof_mode.as_deref().is_some_and(|mode| !matches!(mode, "inherited" | "all")) {
        return Err(bad(c, "`roof_slope_mode` must be `inherited` or `all`"));
    }
    let allow_eave = flag(c, p, "allow_eave_change")?;
    if (roof_mode.is_some() || fields.contains_key("allow_eave_change")) && !fields.contains_key("slope") {
        return Err(bad(c, "roof pitch choices require `slope`"));
    }
    if roof_mode.as_deref() == Some("all") && fields.contains_key("slopes") {
        return Err(bad(c, "give `roof_slope_mode: all` or explicit `slopes`, not both"));
    }
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let mut edited = Vec::new();
    let mut rescaled = Vec::new();
    // Footings the command changes itself, and the ones that follow their wall's base as it goes up or down.
    let moving_footings: Vec<Id> =
        ids.iter().copied().filter(|id| m.elements.get(*id).is_some_and(|e| e.category() == "stripfooting")).collect();
    let mut following: Vec<(Id, Element)> = Vec::new();
    let mut section_updates: Vec<(Id, Element)> = Vec::new();
    // Systems put on another type: their already-generated members are laid again from the new rule.
    let mut regenerate: Vec<Id> = Vec::new();
    for &id in &ids {
        if m.is_pinned(id)
            && let Some(k) = fields.keys().find(|k| PLACED_BY.contains(&k.as_str()))
        {
            return Err(bad(
                c,
                format!("{} {id} is pinned: `unpin` it first to change `{k}`", m.elements.get(id).map_or("element", Element::category)),
            ));
        }
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        if (roof_mode.is_some() || fields.contains_key("allow_eave_change")) && !matches!(e,Element::Roof(r) if r.extrusion.is_none()) {
            return Err(bad(c, "roof pitch choices apply only to footprint roofs"));
        }
        // A room's floor and ceiling are its room's: `room_finish` lets one go or makes it again, and one that follows a
        // room is where and what the room's type says.
        if matches!(e, Element::Room(_))
            && let Some(k) = ["floor", "ceiling"].into_iter().find(|k| fields.contains_key(*k))
        {
            return Err(bad(c, format!("room {id}: its `{k}` is made by its type; use `room_finish` to disconnect it or make it again")));
        }
        if let Some((room, part)) = m.finish_of(id)
            && let Some(k) = FOLLOWED.iter().find(|k| fields.contains_key(**k))
        {
            return Err(bad(c, connected(m, id, part, room, &format!("its `{k}` is its room's"))));
        }
        // A group's members and levels are its type's: they change in Edit Group, and with its level.
        if crate::groups::instance(e).is_some()
            && let Some(k) = ["members", "levels"].into_iter().find(|k| fields.contains_key(*k))
        {
            return Err(bad(c, format!("{} {id}: its `{k}` follow its type; change them in Edit Group (`edit_group`)", e.category())));
        }
        let mut v = serde_json::to_value(e).map_err(|e| bad(c, e))?;
        let obj = v.as_object_mut().ok_or_else(|| bad(c, format!("element {id} can't be edited")))?;
        for (k, val) in fields {
            let val = match k.as_str() {
                "id" | "ids" | "roof_slope_mode" | "allow_eave_change" => continue,
                // A wall put on another of its lines: what stays where it is ([`modify`]'s notes).
                "keep" if matches!(e, Element::Wall(_)) => match val.as_str() {
                    Some("line" | "body") => continue,
                    _ => return Err(bad(c, format!("wall {id}: `keep` is `line` (its location line stays, the wall moves) or `body`"))),
                },
                // An image's height, and a PDF's scale (1 : n, its paper's size n times), set its width: it keeps its aspect.
                "height" | "scale" if matches!(e, Element::Image(_)) => {
                    let Element::Image(im) = e else { continue };
                    let n = val
                        .as_f64()
                        .filter(|n| n.is_finite() && *n > 0.0)
                        .ok_or_else(|| bad(c, format!("image {id}: `{k}` is a number above 0, not {val}")))?;
                    let width = match k.as_str() {
                        "height" => im.height(m).filter(|h| *h > 0.0).map(|h| n * im.width / h),
                        _ => im.paper(m).map(|[w, _]| n * w),
                    };
                    let width = width.ok_or_else(|| bad(c, format!("image {id} is no PDF's page: give its `width`")))?;
                    obj.insert("width".into(), json!(width));
                    continue;
                }
                // A component's Offset from Host: its host's offset on a plane, else its height over its level. Its Work Plane
                // is what it is on, said, changed with `edit_work_plane`.
                "offset_from_host" if matches!(e, Element::Component(_)) => {
                    match obj.get_mut("host").and_then(Value::as_object_mut) {
                        Some(host) => host.insert("offset".into(), val.clone()),
                        None => obj.insert("offset".into(), val.clone()),
                    };
                    continue;
                }
                "work_plane" if matches!(e, Element::Component(_)) && json!(m.work_plane_name_of(e)) == *val => continue,
                "category" if obj.get("category") == Some(val) => continue,
                "category" => return Err(bad(c, "`category` can't change; delete the element and create another")),
                "level" | "top_level" if val.is_string() => json!(level_param(c, m, p, k)?),
                // A sheet's title block as `sheet` takes it: none as `none` or false, the built-in one as "" or true.
                "title_block" if matches!(e, Element::Sheet(_)) => json!(sheet_title_block(c, val)?),
                // A sheet's orientation as `sheet` takes it: landscape (the default) or portrait.
                "orientation" if matches!(e, Element::Sheet(_)) => json!(sheet_orientation(c, val)?),
                // A sheet's fields by their keys in capitals, as its title block names them, whatever case they're given in.
                "fields" if matches!(e, Element::Sheet(_)) && val.is_object() => {
                    Value::Object(val.as_object().into_iter().flatten().map(|(k, v)| (k.to_ascii_uppercase(), v.clone())).collect())
                }
                _ => val.clone(),
            };
            match obj.get_mut(k) {
                // Into a field that is an object (a plan's view range), the new one merges.
                Some(old) if old.is_object() && val.is_object() => merge(old, &val),
                _ => {
                    let mut new = Value::Null;
                    merge(&mut new, &val);
                    obj.insert(k.clone(), new);
                }
            }
        }
        let mut e2 = serde_json::from_value::<Element>(v).map_err(|e| bad(c, format!("element {id}: {e}")))?;
        // A Framing System put on another of its types takes the type's kind and rule; its contour and members stay.
        if let (Element::FramingSystem(old), Element::FramingSystem(new)) = (e, &mut e2)
            && (old.type_name != new.type_name || fields.contains_key("type"))
            && !new.type_name.is_empty()
            && let Some(t) = m.types.framing_system.get(&new.type_name)
        {
            if t.framing_type.as_deref().unwrap_or("").trim().is_empty() {
                return Err(bad(
                    c,
                    format!("the Framing System type `{}` has no Framing Rule; edit it and choose one first", new.type_name),
                ));
            }
            new.rule = t.rule(m);
            let system = m.guid(id);
            for (mid, me) in &m.elements {
                let Element::FramingMember(mb) = me else { continue };
                if mb.system != Some(system) {
                    continue;
                }
                let Some(section) = t.sections.get(mb.role.name()) else { continue };
                let mut mb = mb.clone();
                mb.width = section.width;
                mb.depth = section.depth;
                mb.plies = section.plies;
                mb.plies_axis = section.plies_axis;
                mb.material = section.material.clone();
                mb.density = section.density;
                section_updates.push((*mid, Element::FramingMember(mb)));
            }
            regenerate.push(id);
        }
        if let (Element::Roof(old), Element::Roof(next)) = (e, &mut e2)
            && old.extrusion.is_none()
            && next.extrusion.is_none()
            && fields.contains_key("slope")
        {
            *next = m.roof_with_pitch(next, next.slope, roof_mode.as_deref() == Some("all"))?;
            let individual = m.roof_pitch_summary(old)?.individual || m.roof_pitch_summary(next)?.individual;
            if old.slope != next.slope && individual {
                let delta = m.roof_eave_height(next) - m.roof_eave_height(old);
                if roof_mode.is_none() {
                    return Err(bad(
                        c,
                        format!(
                            "roof {id}: choose `roof_slope_mode` (`inherited` keeps individual pitches; `all` changes all defining pitches). Eave height change: {delta:+.3} mm"
                        ),
                    ));
                }
                if delta.abs() > 1e-6 && !allow_eave {
                    return Err(bad(
                        c,
                        format!("roof {id}: eave height changes by {delta:+.3} mm; accept with `allow_eave_change: true` or cancel"),
                    ));
                }
            }
        }
        // A near clip of 0 is the view's line, which a file leaves out: kept as none. A negative or NaN one is left for
        // the model to refuse.
        if let Element::Section(section) | Element::Elevation(section) = &mut e2 {
            section.near = section.near.filter(|n| *n != 0.0);
        }
        // A note's new text keeps its runs on what didn't change, unless it is given runs of its own.
        if let (Element::Text(old), Element::Text(n)) = (e, &mut e2)
            && old.text != n.text
            && !fields.contains_key("runs")
        {
            n.runs = crate::text::remap(&old.text, &n.text, &old.runs);
        }
        if let (Element::Viewport(old), Element::Viewport(new)) = (e, &mut e2) {
            new.angle = crate::model::normalize_angle(new.angle);
            if new.follow_scale && (!old.follow_scale || fields.get("follow_scale") == Some(&Value::Bool(true))) {
                // Told to follow (again), it takes its view's scale now, not at the view's next change, whatever `scale` is
                // given with it.
                new.scale = graphics::scale_of(m, new.view);
            } else if new.scale != old.scale {
                // A viewport given a scale of its own keeps it: its view's scale no longer moves it.
                new.follow_scale = false;
            }
        }
        graphics::check_followed(m, e, &e2).map_err(|err| bad(c, format!("element {id}: {err}")))?;
        // A strip footing glued to the wall keeps its top on the wall's base: raised or lowered along its level
        // (its `base_offset` or the level's), the footing rises or falls with it. A footing changed by hand is
        // soon no footing of that wall: the condition is read again from the geometry.
        if let (Element::Wall(old), Element::Wall(w)) = (e, &e2) {
            let (before, after) = (m.base_z(old), m.base_z(w));
            if (after - before).abs() > 1e-9 {
                for (fid, fid_wall) in crate::glue::footings_of(m, &[id]) {
                    if fid_wall != id || moving_footings.contains(&fid) {
                        continue;
                    }
                    let Some(r) = m.run_of(fid) else { continue };
                    if let Some(on) = crate::glue::on_base(m, r, "stripfooting", after)
                        && let Some(e) = Element::of_run("stripfooting", on)
                    {
                        following.push((fid, e));
                    }
                }
            }
        }
        // A wall put on another of its lines keeps its line where it is, and moves across it, as its joins keep their
        // corners (`walls::ends_meet`); with `keep: body` the wall stays where it is and its line moves across it instead.
        if let (Element::Wall(old), Element::Wall(w)) = (e, &mut e2)
            && old.location != w.location
            && fields.get("keep").and_then(Value::as_str) == Some("body")
            && !fields.contains_key("start")
            && !fields.contains_key("end")
        {
            let (before, after) = (walls::faces(m, &Wall { location: old.location, ..w.clone() }).0, walls::faces(m, w).0);
            let axis = Axis::of(w);
            let length = axis.length();
            (w.start, w.end) = (micron(axis.at(0.0, before - after)), micron(axis.at(length, before - after)));
            // Along an arc, its doors' and windows' offsets grow or shrink with it.
            let k = Axis::of(w).length() / length.max(1e-9);
            if (k - 1.0).abs() > 1e-12 {
                for (oid, oe) in &m.elements {
                    if let Element::Door(o) | Element::Window(o) = oe
                        && m.same(o.host, id)
                    {
                        let mut o = o.clone();
                        o.offset *= k;
                        rescaled.push((*oid, if matches!(oe, Element::Door(_)) { Element::Door(o) } else { Element::Window(o) }));
                    }
                }
            }
        }
        edited.push((id, e2));
    }
    edited.extend(rescaled);
    edited.extend(section_updates);
    // A footing under a wall raised or lowered goes with it, unless the command set the footing itself.
    for (fid, e) in following {
        if !ids.contains(&fid) {
            edited.retain(|(id, _)| *id != fid);
            edited.push((fid, e));
        }
    }
    // A turned viewport may reach past the paper, as `place` says; report the first that does.
    let warning = edited.iter().find_map(|(_, e)| match e {
        Element::Viewport(v) => sheet::off_paper(&s.model, v.sheet, v.view, v.scale, v.at, v.angle, v.detail_number),
        _ => None,
    });
    let m = s.model_mut();
    for (id, e) in edited {
        m.elements.insert(id, e);
    }
    for id in regenerate {
        // A system that already had generated members follows its new type; one that had none waits for `generate`.
        let m = &*s.model;
        let generated = m
            .elements
            .iter()
            .any(|(_, e)| matches!(e, Element::FramingMember(mb) if mb.system == Some(m.guid(id)) && mb.key.starts_with("auto/")));
        if !generated {
            continue;
        }
        let guid = m.guid(id);
        let specs = match m.elements.get(id) {
            Some(Element::FramingSystem(sys)) => auto_members(m, sys, guid).0,
            _ => continue,
        };
        apply_auto_members(s.model_mut(), id, specs);
    }
    match (p.get("ids"), ids.as_slice()) {
        (None, [one]) => Ok(element_json(&s.model, *one)),
        _ => {
            let mut out = json!({"modified": ids});
            if let Some(w) = warning {
                out["warning"] = json!(w);
            }
            Ok(out)
        }
    }
}
