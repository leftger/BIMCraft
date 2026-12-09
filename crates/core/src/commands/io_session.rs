#[allow(unused_imports)]
use super::*;

/// Project and family files this large or larger (a project's JSON, inflated) are refused when nothing measures memory
/// (`memory.rs`): about 8 GB to read. The annotated 100-storey reference tower is about 340 MB of JSON.
pub(super) const MAX_FILE: u64 = 1 << 30;

/// IFC files this large or larger are refused when nothing measures memory. Reading one peaks at about 12 to 14 times its size
/// ([`memory::IFC`]), so one just under 512 MiB stays under about 8 GB.
pub(super) const MAX_IFC: u64 = 512 << 20;

/// Files of `extension` (in lower case) this large or larger are refused by `open` when nothing measures memory: an IFC file at
/// [`MAX_IFC`], a project at [`MAX_FILE`]. With a meter, what the machine has free is the limit ([`memory::Budget`]).
pub(super) fn max_file(extension: &str) -> u64 {
    if extension == "ifc" { MAX_IFC } else { MAX_FILE }
}

pub(super) fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub(super) fn new(s: &mut Session, p: &Value) -> R {
    let c = "new";
    let language = match string(c, p, "language")? {
        Some(code) => Some(language_param(c, &code)?),
        None => None,
    };
    // With a file, `new` starts a project on disk (`new_at`); without one it stays a project with no file until it is saved.
    let file = match (string(c, p, "file")?, string(c, p, "path")?) {
        (Some(file), Some(path)) if file != path => {
            return Err(bad(c, "give `file` or `path`, not both; they name the same file"));
        }
        (Some(file), _) | (None, Some(file)) => Some(file),
        (None, None) => None,
    };
    if let Some(file) = file {
        let name = string(c, p, "name")?;
        return new_at(s, Path::new(&file), name.as_deref(), flag(c, p, "overwrite")?, flag(c, p, "discard_current")?, language);
    }
    let language = language.unwrap_or(Language::English);
    let name = string(c, p, "name")?.unwrap_or_else(|| language.word("Project").into());
    s.reset(Model::new_in(&name, language), None);
    Ok(json!({"name": name, "language": language.code()}))
}

/// `new` as a project file: an empty project written to `file` atomically, and taken as the session's own only once it is there.
/// Before replacing the current project, one with unsaved changes is saved to its own file; one that has never been saved is
/// refused unless `discard_current`.
pub(crate) fn new_at(
    s: &mut Session,
    file: &Path,
    name: Option<&str>,
    overwrite: bool,
    discard_current: bool,
    language: Option<Language>,
) -> R {
    let c = "new";
    if !matches!(ext(file).as_str(), "bimc" | "bimcraft" | "json") {
        return Err(bad(c, format!("{}: a project is .bimc, .bimcraft or .json; a template is made with `save`", file.display())));
    }
    if file.exists() && !overwrite {
        return Err(bad(c, format!("{} exists; pass overwrite: true", file.display())));
    }
    // A folder that isn't there cannot be written to: say so before the current project is auto-saved for nothing.
    if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty())
        && !parent.is_dir()
    {
        return Err(bad(c, format!("{}: No such file or directory", file.display())));
    }
    let saved_current = if discard_current { None } else { auto_save_current(s, c)? };
    let language = language.unwrap_or(s.model.language);
    let name = name
        .map(str::to_string)
        .or_else(|| file.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| language.word("Project").into());
    let model = Model::new_in(&name, language);
    let text = model.to_json().map_err(|e| bad(c, e))?;
    crate::autosave::atomic_write(file, &text).map_err(|e| bad(c, e))?;
    s.reset(model, Some(file.to_path_buf()));
    s.mark_saved();
    Ok(json!({"path": file, "name": name, "saved_current": saved_current}))
}

/// `open` with the current project saved first when it changed: the narrow path an agent takes to replace the project, and
/// what the `open` command now does. A file that cannot be read leaves the current project as it was (and, if it was auto-saved,
/// saved with its changes).
pub(crate) fn open_at(s: &mut Session, file: &Path, discard_current: bool, p: &Value) -> R {
    let c = "open";
    let saved_current = if discard_current { None } else { auto_save_current(s, c)? };
    let mut params = p.clone();
    if let Some(o) = params.as_object_mut() {
        o.insert("path".into(), json!(file.to_string_lossy()));
    }
    let reply = open_file(s, &params)?;
    let mut reply = with_links(s, reply);
    // The links are re-read after the file is opened and may touch the model: the baseline must follow them.
    s.mark_saved();
    reply["saved_current"] = saved_current.map_or(Value::Null, |path| json!(path));
    Ok(reply)
}

/// Save `s` to its own file when it changed, before a project-replacing action. A project that has never been saved cannot be
/// auto-saved: the caller decides whether to refuse. The path is the session's own, never the file about to be opened.
pub(super) fn auto_save_current(s: &mut Session, action: &str) -> Result<Option<PathBuf>, String> {
    if !s.dirty() {
        return Ok(None);
    }
    let Some(path) = s.path.clone() else {
        return Err(format!("{action}: the current project has never been saved; save it first or pass discard_current: true"));
    };
    save_at(s, Some(&path), &json!({})).map_err(|e| {
        let why = e.strip_prefix("save: ").unwrap_or(&e);
        let then = if action == "open" { "the project was not opened" } else { "the new project was not created" };
        format!("{action}: could not save {why}; {then}")
    })?;
    s.mark_saved();
    Ok(Some(path))
}

impl Session {
    /// Save the project to its own file when it changed, before a project-replacing action (`open`, a window's Revit import).
    /// `action` names the action in an error; a project that has never been saved is refused.
    pub fn auto_save_current(&mut self, action: &str) -> Result<Option<PathBuf>, String> {
        auto_save_current(self, action)
    }
}

pub(super) fn language_param(c: &str, code: &str) -> Result<Language, String> {
    let codes = Language::ALL.map(Language::code).join(", ");
    Language::from_code(code).ok_or_else(|| bad(c, format!("`{code}` is no language here; use one of {codes}")))
}

pub(super) fn language(s: &mut Session, p: &Value) -> R {
    let c = "language";
    if let Some(code) = string(c, p, "code")? {
        let l = language_param(c, &code)?;
        if l != s.model.language {
            s.model_mut().language = l;
        }
    }
    Ok(json!({"language": s.model.language.code()}))
}

/// The most fields `open` names as left out of a file; it says how many there were in all.
pub(super) const MAX_LEFT_OUT: usize = 100;

pub(super) fn open(s: &mut Session, p: &Value) -> R {
    let c = "open";
    let file = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?);
    open_at(s, &file, flag(c, p, "discard_current")?, p)
}

/// `reply` of an open, with the links that couldn't be read once the project is read.
pub(super) fn with_links(s: &mut Session, mut reply: Value) -> Value {
    let failed = relink(s);
    if !failed.is_empty() {
        reply["links_not_loaded"] = json!(failed);
    }
    let failed = relink_cads(s);
    if !failed.is_empty() {
        reply["cads_not_reloaded"] = json!(failed);
    }
    reply
}

/// `ifc_survey`: what an IFC file holds, counted (`survey.rs`).
pub(super) fn ifc_survey(_s: &mut Session, p: &Value) -> R {
    let c = "ifc_survey";
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?);
    if ext(&path) != "ifc" {
        return Err(bad(c, "`path` is an .ifc file"));
    }
    let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
    // Held to the memory the machine has free, where the app measures it; else to a fixed size, as `open` is.
    let budget = match memory::Budget::start(size, memory::IFC) {
        Ok(Some(budget)) => budget,
        Ok(None) => {
            if size >= MAX_IFC {
                return Err(bad(c, format!("{} is too large ({size} bytes; `ifc_survey` takes one under {MAX_IFC})", path.display())));
            }
            memory::Budget::none()
        }
        Err(e) => return Err(bad(c, format!("{}: {e}", path.display()))),
    };
    let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    let file = crate::step::parse_within(&bytes, &budget).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    Ok(crate::survey::of(&file, &bytes))
}

/// `open`, but for what its links read.
pub(super) fn open_file(s: &mut Session, p: &Value) -> R {
    let c = "open";
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?);
    // A template's content comes in as a new project: the file is let go once it is read.
    let template = match p.get("as_template") {
        v if absent(v) => false,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`as_template` is true or false, not {v}"))),
        None => false,
    } || ext(&path) == crate::files::TEMPLATE;
    let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
    let ifc = ext(&path) == "ifc";
    // Held to the memory the machine has free, where the app measures it; else to a fixed size.
    let budget = match memory::Budget::start(size, if ifc { memory::IFC } else { memory::PROJECT }) {
        Ok(Some(budget)) => budget,
        Ok(None) => {
            let most = max_file(&ext(&path));
            if size >= most {
                return Err(bad(c, format!("{} is too large ({size} bytes; `open` takes one under {most})", path.display())));
            }
            memory::Budget::none()
        }
        Err(e) => return Err(bad(c, format!("{}: {e}", path.display()))),
    };
    let progress = s.progress.clone();
    let stage = |name: &'static str| {
        if let Some(p) = &progress {
            p.stage(name, 0);
        }
    };
    let budget = budget.watched(progress.clone());
    // IFC comes in as a new project: saving it asks where.
    if ifc {
        stage(ui_msg!("Reading the file"));
        let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let stem = path.file_stem().map_or_else(|| "Project".into(), |s| s.to_string_lossy().into_owned());
        // What the file's GUIDs are seeded from is worked out on another core as the file is read.
        let (file, seed) = rayon::join(|| crate::step::parse_within(&bytes, &budget), || crate::import::seed(&bytes));
        let file = file.map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        // The text is freed before the model is built from it, so the two are not both held at the peak.
        drop(bytes);
        let i = crate::import::from_step(file, &stem, seed, &budget).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for e in i.model.elements.values() {
            *counts.entry(e.category()).or_default() += 1;
        }
        // What came in as generic components, of the IFC classes BIMCraft has no element for.
        let generic = i
            .model
            .elements
            .values()
            .filter(|e| matches!(e, Element::Component(c) if i.model.families.get(&c.family).is_some_and(|f| f.remembered().is_some())))
            .count();
        let reply = json!({"path": path, "name": i.model.name, "format": i.schema, "elements": counts, "generic": generic,
            "skipped": i.skipped, "moved": i.moved});
        s.reset(i.model, None);
        return Ok(reply);
    }
    stage(ui_msg!("Reading the file"));
    let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    // A project in its container takes what its JSON does: held to the memory there is for that, or to the fixed size.
    let inflated = crate::bimc::is_zip(&bytes).then(|| crate::bimc::inflated_size(&bytes)).flatten();
    let budget = match inflated {
        Some(json) => match memory::Budget::start(json, memory::PROJECT) {
            Ok(Some(b)) => b,
            Ok(None) if json >= MAX_FILE => {
                return Err(bad(c, format!("{} is too large ({json} bytes of JSON; `open` takes one under {MAX_FILE})", path.display())));
            }
            Ok(None) => memory::Budget::none(),
            Err(e) => return Err(bad(c, format!("{}: {e}", path.display()))),
        },
        None => budget,
    };
    let budget = budget.watched(progress.clone());
    let most = budget.left().unwrap_or(MAX_FILE);
    stage(ui_msg!("Unpacking the project"));
    let text = crate::bimc::unpack(bytes, most).map_err(|e| bad(c, format!("{} is not a BIMCraft project: {e}", path.display())))?;
    let (mut m, left_out) = Model::read_within(&text, &budget).map_err(|e| match budget.check() {
        Ok(()) => bad(c, format!("{} is not a BIMCraft project: {e}", path.display())),
        Err(_) => bad(c, format!("{}: {e}", path.display())),
    })?;
    drop(text);
    m.adopt_materials();
    // A project parameter named as a phase or a design option is held under is from before they were: it keeps its values, renamed.
    let mut renamed = BTreeMap::new();
    if m.parameters.keys().any(|n| phasing::reserved(n) || paint::reserved(n) || massing::reserved(n)) {
        let mut t = Session::new();
        t.model = Arc::new(m);
        let olds: Vec<String> =
            t.model.parameters.keys().filter(|n| phasing::reserved(n) || paint::reserved(n) || massing::reserved(n)).cloned().collect();
        for old in olds {
            let new = (1..)
                .map(|i| if i == 1 { format!("{old} Parameter") } else { format!("{old} Parameter {i}") })
                .find(|n| !t.model.parameters.contains_key(n))
                .unwrap_or_default();
            parameter(&mut t, &json!({"name": old, "rename": new})).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            renamed.insert(old, new);
        }
        m = Arc::unwrap_or_clone(t.model);
    }
    budget.check().map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    stage(ui_msg!("Checking the model"));
    m.sync_library();
    let repairs = m.repair_line_patterns();
    // The window says these too; the terminal gets them as well, for a bug report pasted from there.
    for w in &repairs {
        eprintln!("{}: {w}", path.display());
    }
    m.check().map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    budget.check().map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    let name = m.name.clone();
    s.reset(m, (!template).then(|| path.clone()));
    let mut reply = json!({"path": path, "name": name});
    if template {
        reply["template"] = json!(true);
    }
    // A formula saying a name its family lacks, which this BIMCraft refuses a command making: the file opens, saying so.
    let mut warnings: Vec<String> = repairs;
    warnings.extend(s.model.families.iter().flat_map(|(n, f)| f.unknown_names().into_iter().map(move |w| format!("family `{n}`: {w}"))));
    if !warnings.is_empty() {
        reply["warnings"] = json!(warnings);
    }
    if !renamed.is_empty() {
        reply["renamed"] = json!(renamed);
    }
    if !left_out.is_empty() {
        // A hostile file may name a million keys: the reply lists the first few and counts them all.
        reply["left_out"] = json!(left_out.iter().take(MAX_LEFT_OUT).collect::<Vec<_>>());
        reply["left_out_count"] = json!(left_out.len());
    }
    Ok(reply)
}

pub(super) fn select_by_id(s: &mut Session, p: &Value) -> R {
    let c = "select_by_id";
    let text = match p.get("text") {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(a)) if a.len() <= crate::inquiry::MAX_NAMES => {
            a.iter().map(|v| v.as_str().map_or_else(|| v.to_string(), String::from)).collect::<Vec<_>>().join(" ")
        }
        _ => return Err(bad(c, "`text`, the ids, GUIDs or IFC GlobalIds to find, is required")),
    };
    let found = crate::inquiry::find(&s.model, &text);
    let shown = crate::inquiry::shown(&s.model, &found.ids);
    Ok(json!({
        "ids": found.ids,
        "library": found.library,
        "missing": found.missing,
        "plan": shown.map(|(level, _)| level),
        "extent": shown.map(|(_, [lo, hi])| [micron(lo), micron(hi)]),
    }))
}

pub(super) fn select_instances(s: &mut Session, p: &Value) -> R {
    let c = "select_instances";
    let m = &s.model;
    let limit = m.elements.len().max(MAX_POINTS);
    let explicit = ["category", "family", "type"].iter().any(|key| !absent(p.get(key)));
    let types = if explicit {
        if !absent(p.get("ids")) || !absent(p.get("id")) {
            return Err(bad(c, "give selected ids or a library type, not both"));
        }
        let entry = entry_of(c, m, p)?;
        if !matches!(entry.0, LibKind::Type(_) | LibKind::FamilyType | LibKind::GridType) {
            return Err(bad(c, "give a type as well as its family"));
        }
        BTreeSet::from([entry])
    } else {
        let ids = ids_param_with_limit(c, m, p, limit)?;
        let types: BTreeSet<_> = ids.iter().filter_map(|id| m.elements.get(*id)).filter_map(crate::selection::instance_type).collect();
        if types.is_empty() {
            return Err(bad(c, "select an element that has a type first"));
        }
        types
    };
    let within = match p.get("within") {
        None | Some(Value::Null) => None,
        Some(v) => Some(ids_param_with_limit(c, m, &json!({"ids": v}), limit)?),
    };
    Ok(json!({"ids": crate::selection::instances(m, &types, within.as_deref())}))
}

pub(super) fn filter_selection(s: &mut Session, p: &Value) -> R {
    let c = "filter_selection";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let fields = crate::selection::common(m, &ids);
    let by = string(c, p, "by")?.unwrap_or_else(|| crate::selection::CATEGORY.into());
    if !fields.iter().any(|(n, _)| *n == by) {
        let names: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
        return Err(bad(c, format!("`{by}` isn't a parameter every element has; they share: {}", names.join(", "))));
    }
    let groups = crate::selection::groups(m, &ids, &by);
    let mut reply = json!({
        "by": by,
        "fields": fields.iter().map(|(n, _)| n).collect::<Vec<_>>(),
        "groups": groups.iter().map(|g| json!({"value": g.value, "count": g.ids.len(), "ids": g.ids})).collect::<Vec<_>>(),
    });
    match p.get("keep") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= MAX_POINTS => {
            let keep = a
                .iter()
                .map(|v| match v {
                    Value::String(t) if t.chars().count() <= MAX_TEXT => Ok(t.clone()),
                    v => Err(bad(c, format!("`keep` holds values as text of at most {MAX_TEXT} characters, got {v}"))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            reply["ids"] = json!(crate::selection::kept(m, &ids, &by, &keep));
        }
        Some(v) => return Err(bad(c, format!("`keep` must be a list of values, got {v}"))),
        None => {}
    }
    Ok(reply)
}

pub(super) fn library(s: &mut Session, p: &Value) -> R {
    let c = "library";
    let kind = string(c, p, "kind")?;
    let name = string(c, p, "name")?;
    let rows: Vec<Value> = s
        .model
        .library
        .entries()
        .filter(|(_, e)| kind.as_ref().is_none_or(|k| e.kind.to_string() == *k))
        .filter(|(_, e)| name.as_ref().is_none_or(|n| e.name == *n))
        .map(|(id, e)| json!({"id": id, "guid": e.guid, "kind": e.kind, "name": e.name}))
        .collect();
    // The parts: layers, a family's forms and symbols, each with its id and GUID.
    let parts: Vec<Value> = s
        .model
        .library
        .parts()
        .filter(|(_, x)| kind.as_ref().is_none_or(|k| x.what == k.as_str()))
        .filter(|(_, x)| name.as_ref().is_none_or(|n| x.owner == *n))
        .map(|(id, x)| json!({"id": id, "guid": x.guid, "kind": x.what, "of": x.of, "index": x.index}))
        .collect();
    Ok(json!({"count": rows.len(), "library": rows, "parts": parts}))
}

pub(super) fn ids_of(s: &mut Session, p: &Value) -> R {
    let c = "ids_of";
    let m = &s.model;
    let list = match (p.get("ids"), p.get("id")) {
        (Some(Value::Array(a)), _) if a.len() <= MAX_POINTS => a.clone(),
        (v, Some(one)) if absent(v) => vec![one.clone()],
        _ => return Err(bad(c, "`ids` [id or GUID, …] is required")),
    };
    // An element or a library entry, by id or GUID; a library entry's GUID comes as its name (`Session::execute`).
    let one = |v: &Value| {
        let word = v.as_str().map_or_else(|| v.to_string(), String::from);
        crate::inquiry::one(m, &word)
            .or_else(|| crate::inquiry::library(m, &word))
            .or_else(|| m.library.entries().find(|(_, e)| e.name == word).map(|(id, _)| id))
    };
    let ids =
        list.iter().map(|v| one(v).ok_or_else(|| bad(c, format!("no element or library entry {v}")))).collect::<Result<Vec<_>, _>>()?;
    let rows: Vec<Value> = ids
        .iter()
        .filter_map(|id| crate::inquiry::names(&s.model, *id))
        .map(|n| json!({"id": n.id, "guid": n.guid, "ifc": n.ifc, "category": n.category, "name": n.name}))
        .collect();
    Ok(json!({"elements": rows}))
}

pub(super) fn insert_from(s: &mut Session, p: &Value) -> R {
    let c = "insert";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?;
    // Read as `open` reads it, in a session of its own, or already read on another thread.
    let other = read_for(s, PathBuf::from(&path)).map_err(|e| bad(c, e))?;
    let ids: Vec<Id> = match p.get("ids") {
        v if absent(v) => Vec::new(),
        Some(_) => ids_param(c, &other, p)?,
        None => Vec::new(),
    };
    let same: BTreeSet<String> = match p.get("same_parameters") {
        v if absent(v) => BTreeSet::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| bad(c, "`same_parameters` is a list of parameters' names"))?,
        None => BTreeSet::new(),
    };
    let made = crate::insert::insert_with(s.model_mut(), &other, &ids, &same).map_err(|e| bad(c, e))?;
    let there: BTreeMap<String, Id> = made.ids.iter().map(|(a, b)| (a.to_string(), *b)).collect();
    Ok(json!({"ids": there, "copies": made.copies, "library": made.library, "left_out": made.left_out, "parameters": made.parameters}))
}

/// The project a link's `path` names, read as `open` reads it: its own links are not followed.
pub(super) fn read_link(s: &mut Session, path: &str) -> Result<Arc<Model>, String> {
    let full = beside(s, path);
    read_for(s, full)
}

/// The project at `full`: the session's [`ready`](Session::ready) one, if it was read from there, else read now.
pub(super) fn read_for(s: &mut Session, full: PathBuf) -> Result<Arc<Model>, String> {
    if s.ready.as_ref().is_some_and(|(at, _)| *at == full)
        && let Some((_, m)) = s.ready.take()
    {
        return Ok(m);
    }
    read_project(&full, None)
}

/// The project at `path` as a link or `insert` reads it: as `open` does, its own links not followed. `progress` says how far
/// the read has got and stops it on Cancel. A front end reads a big file so on a thread of its own and hands it to the command
/// in [`Session::ready`].
pub fn read_project(path: &Path, progress: Option<Arc<crate::progress::Progress>>) -> Result<Arc<Model>, String> {
    let mut other = Session::new();
    other.progress = progress;
    open_file(&mut other, &json!({"path": path})).map_err(|e| e.trim_start_matches("open: ").to_string())?;
    Ok(other.model)
}

/// What every link of the project reads, again; the links that couldn't be read, as `{name, error}`.
pub(super) fn relink(s: &mut Session) -> Vec<Value> {
    let links: Vec<(Id, String, String, bool)> = s
        .model
        .elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Link(l) => Some((*id, l.name.clone(), l.path.clone(), l.unloaded)),
            _ => None,
        })
        .collect();
    // Each file once, and side by side: a project with four IFC links read them one after another, a third of a minute.
    let mut paths: Vec<String> = links.iter().filter(|l| !l.3).map(|l| l.2.clone()).collect();
    paths.sort();
    paths.dedup();
    let wanted: Vec<(String, PathBuf)> = paths.into_iter().map(|p| (p.clone(), beside(s, &p))).collect();
    let mut read: BTreeMap<String, Result<Arc<Model>, String>> = BTreeMap::new();
    // The one the front end read already, with its box.
    for (path, full) in &wanted {
        if s.ready.as_ref().is_some_and(|(at, _)| at == full)
            && let Some((_, m)) = s.ready.take()
        {
            read.insert(path.clone(), Ok(m));
        }
    }
    let rest: Vec<&(String, PathBuf)> = wanted.iter().filter(|(p, _)| !read.contains_key(p)).collect();
    let side_by_side = rest.len() > 1;
    let together: Vec<(String, Result<Arc<Model>, String>)> = if side_by_side {
        use rayon::prelude::*;
        rest.par_iter().map(|(p, full)| (p.clone(), read_project(full, None))).collect()
    } else {
        rest.iter().map(|(p, full)| (p.clone(), read_project(full, None))).collect()
    };
    for (path, r) in together {
        // What the memory couldn't hold beside the others is read again alone.
        let r = match r {
            Err(_) if side_by_side => wanted.iter().find(|(p, _)| *p == path).map_or(r, |(_, full)| read_project(full, None)),
            r => r,
        };
        read.insert(path, r);
    }
    let mut failed = Vec::new();
    for (_, name, path, unloaded) in links {
        if unloaded {
            Arc::make_mut(&mut s.model).loaded.remove(&path);
            continue;
        }
        match read.get(&path) {
            Some(Ok(m)) => {
                Arc::make_mut(&mut s.model).loaded.insert(path, Arc::clone(m));
            }
            Some(Err(error)) => {
                Arc::make_mut(&mut s.model).loaded.remove(&path);
                failed.push(json!({"name": name, "error": error}));
            }
            None => {
                Arc::make_mut(&mut s.model).loaded.remove(&path);
            }
        }
    }
    failed
}

pub(super) fn link_model(s: &mut Session, p: &Value) -> R {
    let c = "link";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?;
    let other = read_link(s, &path).map_err(|e| bad(c, e))?;
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => Path::new(&path).file_stem().map_or_else(|| "Link".into(), |f| f.to_string_lossy().into_owned()),
    };
    let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let angle = num(c, p, "angle")?.unwrap_or(0.0);
    let by = match string(c, p, "by")? {
        None => crate::link::By::Manual,
        Some(b) => crate::link::By::parse(&b).ok_or_else(|| bad(c, format!("`by` is {}, not `{b}`", crate::link::By::NAMES)))?,
    };
    let location = name_param(c, p, "location")?;
    if let Some(l) = &location
        && other.site_named(l).is_none()
    {
        return Err(bad(c, format!("the linked project has no location `{l}`; it has {}", other.coordinates.names().join(", "))));
    }
    let elements = other.elements.len();
    let link =
        crate::model::Link { name: name.clone(), path: path.clone(), at, angle, by, location, raised: 0.0, placed: None, unloaded: false };
    let (placed, turned, raised) = crate::link::placement(&s.model, &link, &other);
    let mut reply = json!({"name": name, "elements": elements, "at": placed, "angle": turned, "raised": raised});
    let theirs = link.location.as_deref().and_then(|n| other.site_named(n)).unwrap_or(other.site());
    let scales = (s.model.site().scale, theirs.scale);
    if by == crate::link::By::Shared && (scales.0 - scales.1).abs() > 1e-9 {
        reply["warning"] = json!(format!(
            "its location's scale ({}) isn't this project's ({}): a link isn't scaled, so it stands by its origin and turn alone",
            scales.1, scales.0
        ));
    }
    let m = s.model_mut();
    let id = m.insert(Element::Link(link));
    m.loaded.insert(path, other);
    reply["id"] = json!(id);
    Ok(reply)
}

pub(super) fn reload(s: &mut Session, p: &Value) -> R {
    let c = "reload";
    let only = id_opt(c, p, "id")?;
    // One link names its file, which every instance of it reads; without one, every file a loaded link reads.
    let paths: Vec<String> = match only {
        Some(id) => match s.model.elements.get(id) {
            Some(Element::Link(l)) => vec![l.path.clone()],
            _ => return Err(bad(c, format!("element {id} is not a link"))),
        },
        None => {
            let mut paths: Vec<String> = Vec::new();
            for e in s.model.elements.values() {
                if let Element::Link(l) = e
                    && !l.unloaded
                    && !paths.contains(&l.path)
                {
                    paths.push(l.path.clone());
                }
            }
            paths
        }
    };
    let (mut reloaded, mut failed) = (Vec::new(), Vec::new());
    for path in paths {
        let names = link_names(s, &path);
        match read_link(s, &path) {
            Ok(other) => {
                let m = Arc::make_mut(&mut s.model);
                m.loaded.insert(path.clone(), other);
                let unloaded: Vec<Id> = m
                    .elements
                    .iter()
                    .filter(|(_, e)| matches!(e, Element::Link(l) if l.path == path && l.unloaded))
                    .map(|(id, _)| *id)
                    .collect();
                for id in unloaded {
                    if let Some(Element::Link(l)) = m.elements.get_mut(id) {
                        l.unloaded = false;
                    }
                }
                reloaded.extend(names);
            }
            Err(error) => failed.extend(names.into_iter().map(|name| json!({"name": name, "error": error}))),
        }
    }
    Ok(json!({"reloaded": reloaded, "failed": failed}))
}

/// The names of the links that read `path`, in id order.
pub(super) fn link_names(s: &Session, path: &str) -> Vec<String> {
    s.model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Link(l) if l.path == path => Some(l.name.clone()),
            _ => None,
        })
        .collect()
}

/// Reload From, as Manage Links does: every link of the file link `id` reads, reading `path` in its place.
pub(super) fn reload_from(s: &mut Session, p: &Value) -> R {
    let c = "reload_from";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a link, is required"))?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the file to read in its place, is required"))?;
    let old = match s.model.elements.get(id) {
        Some(Element::Link(l)) => l.path.clone(),
        _ => return Err(bad(c, format!("element {id} is not a link"))),
    };
    let other = read_link(s, &path).map_err(|e| bad(c, e))?;
    let elements = other.elements.len();
    let names = link_names(s, &old);
    let m = s.model_mut();
    let ids: Vec<Id> = m.elements.iter().filter(|(_, e)| matches!(e, Element::Link(l) if l.path == old)).map(|(id, _)| *id).collect();
    for id in ids {
        if let Some(Element::Link(l)) = m.elements.get_mut(id) {
            l.path.clone_from(&path);
            l.unloaded = false;
        }
    }
    m.loaded.remove(&old);
    m.loaded.insert(path.clone(), other);
    Ok(json!({"path": path, "links": names, "elements": elements}))
}

/// Unload, as Manage Links does: every link of the file link `id` reads stays where it stands, drawing nothing.
pub(super) fn unload(s: &mut Session, p: &Value) -> R {
    let c = "unload";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a link, is required"))?;
    let path = match s.model.elements.get(id) {
        Some(Element::Link(l)) => l.path.clone(),
        _ => return Err(bad(c, format!("element {id} is not a link"))),
    };
    let names = link_names(s, &path);
    let m = s.model_mut();
    let ids: Vec<Id> = m.elements.iter().filter(|(_, e)| matches!(e, Element::Link(l) if l.path == path)).map(|(id, _)| *id).collect();
    for id in ids {
        if let Some(Element::Link(l)) = m.elements.get_mut(id) {
            l.unloaded = true;
        }
    }
    m.loaded.remove(&path);
    Ok(json!({"unloaded": names, "path": path}))
}

pub(super) fn assets(s: &mut Session, p: &Value) -> R {
    let c = "assets";
    let kind = string(c, p, "kind")?;
    if let Some(k) = &kind
        && !crate::assets::KINDS.contains(&k.as_str())
    {
        return Err(bad(c, format!("`kind` is {}, not `{k}`", crate::assets::KIND_NAMES)));
    }
    Ok(crate::assets::list(&s.model, kind.as_deref()))
}

/// Which assets an export or an import takes: by kind, a list of names or true for all of the kind; none named, every one.
pub(super) fn asset_selection(c: &str, p: &Value) -> Result<crate::bima::Selection, String> {
    let mut sel = crate::bima::Selection::new();
    for kind in crate::assets::KINDS {
        match p.get(kind) {
            v if absent(v) => {}
            Some(Value::Bool(true)) => {
                sel.insert(kind.to_string(), None);
            }
            Some(Value::Array(a)) if a.len() <= crate::bima::MAX_ASSETS => {
                let names: Option<BTreeSet<String>> = a.iter().map(|v| v.as_str().map(str::to_string)).collect();
                let names = names.ok_or_else(|| bad(c, format!("`{kind}` lists names, or is true for all of them")))?;
                sel.insert(kind.to_string(), Some(names));
            }
            Some(v) => return Err(bad(c, format!("`{kind}` lists names, or is true for all of them, not {v}"))),
            None => {}
        }
    }
    Ok(sel)
}

pub(super) fn delete_assets(s: &mut Session, p: &Value) -> R {
    let c = "delete_assets";
    let sel = asset_selection(c, p)?;
    let chosen: Vec<(String, String)> = sel
        .iter()
        .flat_map(|(kind, names)| match names {
            Some(n) => n.iter().map(|n| (kind.clone(), n.clone())).collect::<Vec<_>>(),
            None => crate::assets::names(&s.model, kind).into_iter().map(|n| (kind.clone(), n)).collect(),
        })
        .collect();
    if chosen.is_empty() {
        return Err(bad(c, format!("name the assets to delete, by kind: {}", crate::assets::KIND_NAMES)));
    }
    let done = crate::assets::delete(s.model_mut(), &chosen).map_err(|e| bad(c, e))?;
    Ok(json!({"deleted": done.iter().map(|(k, n)| json!({"kind": k, "name": n})).collect::<Vec<_>>()}))
}

pub(super) fn export_assets(s: &mut Session, p: &Value) -> R {
    let c = "export_assets";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the .bima file to write, is required"))?;
    let sel = asset_selection(c, p)?;
    for (kind, names) in &sel {
        let have = crate::assets::names(&s.model, kind);
        if let Some(missing) = names.iter().flatten().find(|n| !have.contains(n)) {
            return Err(bad(c, format!("the project has no {} named `{missing}`", kind.trim_end_matches('s').replace('_', " "))));
        }
    }
    let (bytes, counts) = crate::bima::export(&s.model, &sel).map_err(|e| bad(c, e))?;
    let full = beside(s, &path);
    crate::bimc::write(&full, &bytes).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let mut reply = json!({"path": full.to_string_lossy()});
    for (kind, n) in counts {
        reply[kind] = json!(n);
    }
    Ok(reply)
}

pub(super) fn import_assets(s: &mut Session, p: &Value) -> R {
    let c = "import_assets";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the .bima file to read, is required"))?;
    let sel = asset_selection(c, p)?;
    let existing = match string(c, p, "existing")? {
        None => crate::bima::Existing::Skip,
        Some(e) => {
            crate::bima::Existing::parse(&e).ok_or_else(|| bad(c, format!("`existing` is {}, not `{e}`", crate::bima::Existing::NAMES)))?
        }
    };
    let full = beside(s, &path);
    let size = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if size > crate::bima::MAX_FILE {
        return Err(bad(c, format!("{} is {size} bytes; an assets file is up to {}", full.display(), crate::bima::MAX_FILE)));
    }
    let bytes = std::fs::read(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let done = crate::bima::import(s.model_mut(), &bytes, &sel, existing).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    Ok(done.json())
}

pub(super) fn links(s: &mut Session, p: &Value) -> R {
    let c = "links";
    let kind = string(c, p, "kind")?;
    if let Some(k) = &kind
        && !crate::link::manage::KINDS.contains(&k.as_str())
    {
        return Err(bad(c, format!("`kind` is {}, not `{k}`", crate::link::manage::KIND_NAMES)));
    }
    Ok(crate::link::manage::list(&s.model, s.path.as_deref(), kind.as_deref()))
}

pub(super) fn save(s: &mut Session, p: &Value) -> R {
    let file = string("save", p, "path")?.map(PathBuf::from);
    save_at(s, file.as_deref(), p)
}

/// `save` to `file`, or to the session's own file where `file` is none (`path?` in the command), with `p`'s options
/// (`compress`, `ifc_origin`). A project file makes the session clean and sets its file; a template and an export are copies and
/// do not.
pub(crate) fn save_at(s: &mut Session, file: Option<&Path>, p: &Value) -> R {
    let c = "save";
    let path = match file {
        Some(file) => file.to_path_buf(),
        None => s.path.clone().ok_or_else(|| bad(c, "`path` is required: this project hasn't been saved yet"))?,
    };
    // A copy written as another file leaves the session with its own file; read-only agents may write that copy, never this one.
    if let Some(how) = s.read_only {
        let own = match s.path.as_deref() {
            Some(own) => same_file(own, &path),
            None => false,
        };
        if own {
            return Err(format!("`save` would write over the project's own file, {}: {how}", crate::engine::READ_ONLY));
        }
    }
    let format = ext(&path);
    let options = crate::export::Options { ifc_origin: ifc_origin(c, p)?, ..Default::default() };
    if format == "ifc" {
        save_through(s, c, "ifc4", &[None], &options, &path)?;
        return Ok(json!({"path": path, "format": "IFC4"}));
    }
    if format == "glb" {
        let out = crate::gltf::export(&s.seen()).map_err(|e| bad(c, e))?;
        std::fs::write(&path, &out.bytes).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        return Ok(json!({"path": path, "format": "glTF 2.0", "elements": out.nodes, "triangles": out.triangles}));
    }
    if format == "pdf" {
        // Every sheet that can be drawn, a page each on its own paper, in the order of their numbers.
        let seen = s.seen();
        let mut sheets: Vec<(&str, Id)> = seen
            .elements
            .iter()
            .filter_map(|(id, e)| match e {
                Element::Sheet(sh) if sh.paper().is_some() && sheet::draw(&seen, *id).is_some() => Some((sh.number.as_str(), *id)),
                _ => None,
            })
            .collect();
        if sheets.is_empty() {
            return Err(bad(c, "there are no sheets to print; make one with `sheet` and `place` views on it"));
        }
        sheets.sort_by(|a, b| a.0.cmp(b.0));
        let ids: Vec<Option<Id>> = sheets.iter().map(|(_, id)| Some(*id)).collect();
        let pages = save_through(s, c, "pdf", &ids, &options, &path)?;
        return Ok(json!({"path": path, "format": "PDF", "pages": pages}));
    }
    if matches!(format.as_str(), "svg" | "png") {
        let level = level_param(c, &s.model, &json!({}), "view")?;
        write_plan(&render::plan(&s.seen(), level, 1600, 1000), &path)?;
        return Ok(json!({"path": path, "format": format}));
    }
    let compressed = write_project(s, c, p, &path)?;
    // A template is a copy for new projects to start from: the project still saves to its own file.
    if format == crate::files::TEMPLATE {
        return Ok(json!({"path": path, "format": "bimcraft", "compressed": compressed, "template": true}));
    }
    // A read-only session writes a copy: the file it writes is not the project's own, and its own stays unsaved.
    if s.read_only.is_none() {
        s.path = Some(path.clone());
        s.mark_saved();
    }
    Ok(json!({"path": path, "format": "bimcraft", "compressed": compressed, "saved": true}))
}

/// The project written to `path` as `save` and `autosave` write it: its JSON compact, zipped where `p` says `compress: true` and
/// the path isn't a `.json`; whether it was.
pub(super) fn write_project(s: &Session, c: &str, p: &Value, path: &Path) -> Result<bool, String> {
    let compress = match p.get("compress") {
        v if absent(v) => false,
        Some(Value::Bool(b)) => *b && ext(path) != "json",
        Some(v) => return Err(bad(c, format!("`compress` is true or false, not {v}"))),
        None => false,
    };
    let text = s.model.to_json().map_err(|e| bad(c, e))?;
    if compress {
        let bytes = crate::bimc::pack(&text, 6).map_err(|e| bad(c, e))?;
        drop(text);
        crate::bimc::write(path, &bytes).map_err(|e| bad(c, e))?;
    } else {
        crate::autosave::atomic_write(path, &text).map_err(|e| bad(c, e))?;
    }
    Ok(compress)
}

/// `ifc_origin`: where an IFC file's coordinates have their origin; internal where it isn't given.
pub(super) fn ifc_origin(c: &str, p: &Value) -> Result<crate::ifc::Origin, String> {
    match string(c, p, "ifc_origin")? {
        None => Ok(crate::ifc::Origin::Internal),
        Some(o) => crate::ifc::Origin::parse(&o).ok_or_else(|| bad(c, format!("`ifc_origin` is {}, not `{o}`", crate::ifc::Origin::NAMES))),
    }
}

/// `ids` (none: the project) written as the registry's `format` to the one file at `path`, as `save` writes its exports: the
/// number of sources written.
pub(super) fn save_through(
    s: &Session,
    c: &str,
    format: &str,
    ids: &[Option<Id>],
    options: &crate::export::Options,
    path: &Path,
) -> Result<usize, String> {
    let f = s.exports.find(format).map_err(|e| bad(c, e))?.clone();
    let seen = s.seen();
    let prepared = ids
        .iter()
        .map(|id| crate::export::prepare_for(&s.model, &seen, *id, f.as_ref()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| bad(c, e))?;
    let out = f.write(&prepared, options, &crate::export::Ctx::quiet()).map_err(|e| bad(c, e))?;
    let [out] = out.as_slice() else {
        return Err(bad(c, format!("{} made {} files where one was asked for", f.label(), out.len())));
    };
    std::fs::write(path, &out.bytes).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    Ok(prepared.len())
}

/// What `export` is asked to export: an element by id or GUID, a view by name, a sheet by number; none or `project`, the
/// project.
pub(super) fn export_source(c: &str, m: &Model, v: &Value) -> Result<Option<Id>, String> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if s.eq_ignore_ascii_case("project") => Ok(None),
        Value::String(s) if Guid::parse(s).is_none() => m
            .view_named(s)
            .or_else(|| m.elements.iter().find_map(|(id, e)| matches!(e, Element::Sheet(sh) if sh.number == *s).then_some(*id)))
            .map(Some)
            .ok_or_else(|| bad(c, format!("there's no view or sheet `{s}`"))),
        v => {
            let g: Guid = serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`{v}` isn't a view, a sheet or `project`")))?;
            m.elements.id(g).map(Some).ok_or_else(|| bad(c, format!("there's no element {v}")))
        }
    }
}

pub(super) fn export(s: &mut Session, p: &Value) -> R {
    let c = "export";
    let m = &s.model;
    let format = string(c, p, "format")?.ok_or_else(|| bad(c, "`format` is required: an id or an extension from `export_formats`"))?;
    let format = s.exports.find(&format).map_err(|e| bad(c, e))?.id().to_string();
    let mut sources = Vec::new();
    let set = name_param(c, p, "print_set")?;
    match (p.get("view"), p.get("views")) {
        _ if set.is_some() && (!absent(p.get("view")) || !absent(p.get("views"))) => {
            return Err(bad(c, "give `print_set`, `view` or `views`, one of them"));
        }
        _ if set.is_some() => {
            let name = set.unwrap_or_default();
            let set = m.print_sets.get(&name).ok_or_else(|| bad(c, format!("there's no print set `{name}`")))?;
            sources.extend(set.views.iter().filter_map(|g| m.elements.id(*g)).map(Some));
            if sources.is_empty() {
                return Err(bad(c, format!("print set `{name}` holds no views")));
            }
        }
        (Some(v), Some(vs)) if !v.is_null() && !vs.is_null() => return Err(bad(c, "give `view` or `views`, not both")),
        (_, Some(Value::Array(vs))) => {
            if vs.is_empty() || vs.len() > 10_000 {
                return Err(bad(c, "`views` is a list of 1 to 10000 views and sheets"));
            }
            for v in vs {
                sources.push(export_source(c, m, v)?);
            }
        }
        (_, Some(v)) if !v.is_null() => return Err(bad(c, format!("`views` is a list, not {v}"))),
        (v, _) => sources.push(export_source(c, m, v.unwrap_or(&Value::Null))?),
    }
    let read = |key: &str| p.get(key).filter(|v| !v.is_null()).cloned();
    let options = crate::export::Options {
        page: match read("page") {
            Some(v) => serde_json::from_value(v).map_err(|e| bad(c, format!("`page`: {e}")))?,
            None => Default::default(),
        },
        quality: match num(c, p, "quality")? {
            Some(q) if (1.0..=100.0).contains(&q) => Some(q as u8),
            Some(q) => return Err(bad(c, format!("`quality` is 1 to 100, not {q}"))),
            None => None,
        },
        ifc_origin: ifc_origin(c, p)?,
        pdf: match read("pdf") {
            Some(v) => serde_json::from_value(v).map_err(|e| bad(c, format!("`pdf`: {e}")))?,
            None => Default::default(),
        },
        selected: match p.get("selected") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(ids)) if ids.len() <= 50_000 => {
                let mut out = Vec::new();
                for v in ids {
                    let g: Guid = serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`selected`: `{v}` isn't an element")))?;
                    let id = m.elements.id(g).ok_or_else(|| bad(c, format!("`selected`: there's no element {v}")))?;
                    out.push(m.guid(id));
                }
                out
            }
            Some(v) => return Err(bad(c, format!("`selected` is a list of at most 50000 elements, not {v}"))),
        },
    };
    let folders = match read("folders") {
        Some(v) => serde_json::from_value(v).map_err(|e| bad(c, format!("`folders`: {e}")))?,
        None => Default::default(),
    };
    let items: Vec<crate::export::Item> =
        sources.iter().map(|id| crate::export::Item { view: id.map(|id| m.guid(id)), format: format.clone() }).collect();
    // One file at `path`: its folder and its name as they are, a PDF's several sources its pages.
    let job = match (string(c, p, "path")?, string(c, p, "folder")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path` (one file) or `folder` (a file each), not both")),
        (Some(path), None) => {
            let path = PathBuf::from(path);
            let stem = path.file_stem().map(|s| s.to_string_lossy().replace('{', "{{").replace('}', "}}")).unwrap_or_default();
            if stem.is_empty() {
                return Err(bad(c, "`path` names no file"));
            }
            let folder = path.parent().filter(|f| !f.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), PathBuf::from);
            crate::export::Job {
                items,
                folder,
                name: Some(stem.clone()),
                combine: Some(stem),
                overwrite: true,
                options,
                ..Default::default()
            }
        }
        (None, Some(folder)) => crate::export::Job {
            items,
            folder: PathBuf::from(folder),
            name: string(c, p, "name")?,
            folders,
            combine: string(c, p, "combine")?,
            overwrite: flag(c, p, "overwrite")?,
            options,
            ..Default::default()
        },
        (None, None) => return Err(bad(c, "`path` (one file) or `folder` (a file each) is required")),
    };
    let report = crate::export::run(&s.model, &s.exports, &job, &crate::export::Ctx::quiet()).map_err(|e| bad(c, e))?;
    if report.written.is_empty() {
        let why: Vec<String> = report.failed.iter().map(|f| format!("{}: {}", f.of, f.error)).collect();
        return Err(bad(c, format!("nothing was written; {}", why.join("; "))));
    }
    Ok(json!(report))
}

pub(super) fn export_formats(s: &mut Session, _: &Value) -> R {
    let formats: Vec<Value> = s
        .exports
        .all()
        .iter()
        .map(|f| {
            json!({"id": f.id(), "label": f.label(), "extension": f.extension(), "family": f.family(), "status": f.status(),
                "takes": f.takes(), "combines": f.combines(), "paged": f.paged()})
        })
        .collect();
    let mut tokens: Vec<String> = crate::export::ModelTokens::NAMES.iter().map(|n| n.to_string()).collect();
    tokens.extend(crate::export::ModelTokens::information().iter().map(|n| n.to_string()));
    tokens.extend(crate::export::ModelTokens::parameters(&s.model));
    Ok(json!({"formats": formats, "tokens": tokens}))
}

pub(super) fn autosave(s: &mut Session, p: &Value) -> R {
    let path = PathBuf::from(string("autosave", p, "path")?.ok_or_else(|| bad("autosave", "`path` is required"))?);
    if s.path.as_ref() == Some(&path) {
        return Err(bad("autosave", "the recovery file must differ from the saved project"));
    }
    // As large as the project is: `recover` opens it held to the memory that's free, as `open` does.
    let compressed = write_project(s, "autosave", p, &path)?;
    Ok(json!({"path": path, "format": "bimcraft", "compressed": compressed}))
}

pub(super) fn recover(s: &mut Session, p: &Value) -> R {
    // Parse all params before open resets the session, so invalid input cannot partially recover.
    let project = string("recover", p, "project")?.map(PathBuf::from);
    let result = open_file(s, p)?;
    // Its links are read from where the project lives, not from where the backup does.
    s.path = project;
    Ok(with_links(s, result))
}

/// Standard base64, for images in JSON replies.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
    out
}

pub(super) fn write_plan(d: &render::Drawing, path: &Path) -> Result<(), String> {
    let bytes = match ext(path).as_str() {
        "svg" => render::svg(d).into_bytes(),
        "png" => render::png(d)?,
        other => return Err(format!("render: write a .png or .svg, not `.{other}`")),
    };
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A picture that only comes as PNG (the 3D view, a section): written to `path`, a .png, when
/// there is one, else returned in base64; `info` says what it is.
pub(super) fn png_reply(c: &str, p: &Value, png: Vec<u8>, mut info: Value) -> R {
    match string(c, p, "path")? {
        Some(path) if ext(Path::new(&path)) == "png" => {
            std::fs::write(&path, png).map_err(|e| bad(c, format!("{path}: {e}")))?;
            info["path"] = json!(path);
        }
        Some(path) => return Err(bad(c, format!("only plans make SVGs; save this view as .png, not as {path}"))),
        None => info["pngBase64"] = json!(base64(&png)),
    }
    Ok(info)
}

/// A family drawn on its own: its `type` standing in a model of its own — in a wall `wall_thickness`
/// mm thick if it's a door's or a window's, on a floor of its own footprint if it isn't — and that
/// model drawn by [`render_view`]. Nothing of this project's is touched and nothing is left in it:
/// what a preview costs the project is nothing, no element and no undo step.
pub(super) fn family_preview(s: &mut Session, p: &Value) -> R {
    let c = "render";
    let name = string(c, p, "family")?.ok_or_else(|| bad(c, "`family` is required: the family to draw"))?;
    let family = s.model.families.get(&name).ok_or_else(|| bad(c, format!("there's no family `{name}`; `inspect` lists them")))?.clone();
    let ty = string(c, p, "type")?.unwrap_or_else(|| family.types.keys().next().cloned().unwrap_or_default());
    if ty.is_empty() {
        return Err(bad(c, format!("family `{name}` has no type to draw")));
    }
    if !family.types.contains_key(&ty) {
        let types: Vec<&str> = family.types.keys().map(String::as_str).collect();
        return Err(bad(c, format!("family `{name}` has no type `{ty}` (there are: {})", types.join(", "))));
    }
    let mut mode = string(c, p, "mode")?.unwrap_or_else(|| "3d".into());
    if !matches!(mode.as_str(), "3d" | "plan" | "elevation") {
        return Err(bad(c, format!("`mode` is 3d, plan or elevation, not `{mode}`")));
    }
    // An annotation family is a drawing: its preview is the plan, at its own millimetres.
    if family.is_annotation() {
        mode = "plan".into();
    }
    let wall = num(c, p, "wall_thickness")?.unwrap_or(crate::family::DEFAULT_WALL);
    if !(0.0..MAX_COORD).contains(&wall) {
        return Err(bad(c, format!("`wall_thickness` must be mm above zero and up to {MAX_COORD}, got {wall}")));
    }
    // What its type comes to, so the host is sized to the opening it makes.
    let values = family
        .values_in(&ty, &BTreeMap::new(), crate::family::DEFAULT_WALL)
        .map_err(|e| bad(c, format!("family `{name}` type `{ty}`: {e}")))?;
    let number = |what: &str| match values.get(what) {
        Some(crate::family::Val::Number(x)) => Some(*x),
        _ => None,
    };
    // A model of its own, holding the project's materials so what's drawn looks as it would here.
    let mut scratch = Session::new();
    {
        let m = scratch.model_mut();
        m.preview_library(&s.model);
        // The preview stands the family at its own size: an annotation's paper scaling is a view's, not a preview's.
        let mut shown = family.clone();
        if shown.is_annotation() {
            shown.scale_with_view = false;
        }
        m.families.insert(name.clone(), shown);
        m.adopt_materials();
    }
    let made = |r: R, what: &str| r.map_err(|e| bad(c, format!("{what}: {e}")));
    if family.category.hosted() {
        // A wall as thick as asked, long and tall enough for the opening to stand whole in it.
        let width = number(crate::family::WIDTH).unwrap_or(1000.0);
        let height = number(crate::family::HEIGHT).unwrap_or(2100.0);
        let span = (width * 2.0 + 1000.0).max(4000.0);
        let tall = (height + 900.0).max(3000.0);
        made(
            scratch.execute("type", &json!({"category": "wall", "name": "Family Preview Wall", "thickness": wall})),
            "a wall of that thickness",
        )?;
        made(
            scratch.execute(
                "wall",
                &json!({"points": [[-span / 2.0, 0.0], [span / 2.0, 0.0]], "type": "Family Preview Wall", "height": tall}),
            ),
            "a wall for it to stand in",
        )?;
        let kind = if family.category == crate::family::Category::Door { "door" } else { "window" };
        made(scratch.execute(kind, &json!({"at": [0.0, 0.0], "family": name, "type": ty})), "the opening")?;
    } else if family.is_annotation() {
        // Its symbols on a sheet of paper, where a millimetre of the family is a millimetre of the sheet.
        made(
            scratch
                .execute("sheet", &json!({"number": "PREVIEW", "name": "Annotation Preview", "size": "100 x 100", "title_block": "none"})),
            "a sheet",
        )?;
        let [lo, _hi] = crate::family::annotation::bounds(&family, &values).ok().flatten().unwrap_or([P2(0.0, 0.0), P2(100.0, 50.0)]);
        made(
            scratch.execute("annotation", &json!({"family": name, "type": ty, "sheet": "PREVIEW", "at": [30.0 - lo.0, 40.0 - lo.1]})),
            "the annotation",
        )?;
    } else {
        // A floor over its own footprint, so it stands on something and the picture has a ground.
        let mut box_ = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for shape in family.shapes(&values) {
            box_[0] = box_[0].min(shape.min[0]);
            box_[1] = box_[1].min(shape.min[1]);
            box_[2] = box_[2].max(shape.max[0]);
            box_[3] = box_[3].max(shape.max[1]);
        }
        if !box_[0].is_finite() || box_[2] < box_[0] || box_[3] < box_[1] {
            box_ = [-1000.0, -1000.0, 1000.0, 1000.0];
        }
        // The component stands by its insertion point, its family's origin, at the project's (O1).
        let [ox, oy, _] = family.origin();
        box_ = [box_[0] - ox, box_[1] - oy, box_[2] - ox, box_[3] - oy];
        let pad = 500.0;
        let (x0, y0, x1, y1) = (box_[0] - pad, box_[1] - pad, box_[2] + pad, box_[3] + pad);
        made(scratch.execute("floor", &json!({"boundary": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]})), "a floor under it")?;
        made(scratch.execute("component", &json!({"family": name, "type": ty, "at": [0.0, 0.0]})), "the component")?;
    }
    // What the picture is of, without what the preview doesn't take: `render` draws this model,
    // from where the mode asks.
    let mut q = p.clone();
    if let Some(o) = q.as_object_mut() {
        for key in ["family", "mode", "type", "wall_thickness", "ceiling", "eye_elevation"] {
            o.remove(key);
        }
        match mode.as_str() {
            "plan" => {
                for key in ["view", "azimuth", "elevation"] {
                    o.remove(key);
                }
                if family.is_annotation() {
                    o.insert("view".into(), json!("PREVIEW"));
                }
            }
            // Front-on: as seen from the north (+y), level with the model.
            "elevation" => {
                o.insert("view".into(), json!("{3D}"));
                o.insert("azimuth".into(), json!(90.0));
                o.insert("elevation".into(), json!(0.0));
            }
            _ => {
                o.insert("view".into(), json!("{3D}"));
            }
        }
    }
    let mut reply = render_view(&mut scratch, &q)?;
    reply["view"] = json!(name);
    reply["kind"] = json!(format!("family {mode} preview"));
    reply["family"] = json!(name);
    reply["type"] = json!(ty);
    reply["mode"] = json!(mode);
    Ok(reply)
}

pub(super) fn render_view(s: &mut Session, p: &Value) -> R {
    let c = "render";
    // A family on its own, in a model of its own: this project isn't touched by it. `mode` and the
    // rest say so too, for a reply that means a family's preview but forgot to name one.
    if ["family", "type", "mode", "wall_thickness"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null())) {
        return family_preview(s, p);
    }
    // What its links build is in the picture.
    let seen = s.seen();
    let m = &*seen;
    let side = |key: &str, default: usize| count_opt(c, p, key, default).map(|n| n.clamp(16, 8192) as u32);
    let (w, h) = (side("width", 1600)?, side("height", 1000)?);
    let (w3, h3) = (w.min(view3d::MAX_SIDE), h.min(view3d::MAX_SIDE));
    let view = p.get("view");
    // A 3D view: the default `{3D}`, or any view named or id'd as one (a camera view made with `camera`). Its own camera
    // stands the picture where it looks from; the default fitted over the model when it has none.
    let three_d = match view {
        Some(Value::String(v)) if v.eq_ignore_ascii_case("{3D}") || v.eq_ignore_ascii_case("3D") => Some(m.default_3d()),
        Some(Value::String(v)) if Guid::parse(v).is_none() => {
            m.elements.iter().find_map(|(id, e)| matches!(e, Element::View3D(v3) if v3.name == *v).then_some(*id)).map(Some)
        }
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|id| matches!(m.elements.get(id), Some(Element::View3D(_))))
            .map(Some),
        _ => None,
    };
    if let Some(three) = three_d {
        let (azimuth, elevation) = (num(c, p, "azimuth")?.unwrap_or(view3d::AZIMUTH), num(c, p, "elevation")?.unwrap_or(view3d::ELEVATION));
        let scene = view3d::Scene::new(m);
        // As the view asked for says: what it hides, its filters and template, its section box.
        let look = Look::of_3d_view(m, three);
        // Through the view's lens, if it's in perspective, and from as high as the eye is put.
        let held = three.and_then(|v| match m.elements.get(v) {
            Some(Element::View3D(v3)) => Some(v3.clone()),
            _ => None,
        });
        let lens = held.as_ref().and_then(View3D::lens);
        let name = held.as_ref().map_or_else(|| "{3D}".to_string(), |v| v.name.clone());
        let camera = held.as_ref().and_then(|v| v.camera);
        // A camera view is seen from its eye at its target through its lens; the default is fitted over the model.
        let fitted = held
            .as_ref()
            .and_then(|v| view3d::placed_camera(v, w3, h3))
            .unwrap_or_else(|| scene.fit_from(view3d::Camera { lens, ..scene.fit_in(azimuth, elevation, w3, h3, &look) }, &look));
        let cam = match (num(c, p, "eye_elevation")?, lens) {
            (Some(z), Some(_)) if z.is_finite() && z.abs() <= MAX_COORD => fitted.with_eye_elevation(z),
            (Some(z), Some(_)) => return Err(bad(c, format!("`eye_elevation`: {z} mm is not a usable height"))),
            (Some(_), None) => return Err(bad(c, "a parallel 3D view has no eye to raise: turn it to perspective first (`perspective`)")),
            (None, _) => fitted,
        };
        let mut image = scene.render_in(&cam, &[], &look);
        // What its section box cuts, filled.
        if look.section_box().is_some() {
            image.capped(&cam, &view3d::CapSource::new(m).caps_in(m, three, &look), &[], &look);
        }
        // Its background where nothing is drawn.
        if let Some(v) = &held {
            v.background.paint(&mut image, &m.images, &cam);
        }
        // Its dimensions, over the picture.
        if let Some(v) = three {
            crate::dims3d::paint(&mut image, &crate::dims3d::marks(m, v, &cam, &look, crate::dims3d::SCREEN));
        }
        let png = image.png().map_err(|e| bad(c, e))?;
        return png_reply(
            c,
            p,
            png,
            json!({"width": w3, "height": h3, "view": name, "kind": "3D view", "azimuth": cam.azimuth, "elevation": cam.elevation,
                "lens": lens, "eye_elevation": cam.eye_elevation(), "eye": camera.map(|c| c.eye), "target": camera.map(|c| c.target)}),
        );
    }
    // A section or elevation, by name or id.
    let named = |id: &Id, v: &Section| view.and_then(Value::as_str) == Some(v.name.as_str()) || view.and_then(Value::as_u64) == Some(*id);
    let cut = m.elements.iter().find_map(|(id, e)| match e {
        Element::Section(v) | Element::Elevation(v) if named(id, v) => Some((*id, v.name.clone(), e.category())),
        _ => None,
    });
    if let Some((id, name, kind)) = cut {
        let (png, notes) = render::section_png_noted(m, id, render::section_fit(m, id, w3, h3)).map_err(|e| bad(c, e))?;
        return png_reply(c, p, png, with_notes(json!({"width": w3, "height": h3, "view": name, "kind": kind}), &notes));
    }
    // A rebar detail, by name or id: drawn as a sheet draws it, at its scale.
    let detail = m.elements.iter().find_map(|(id, e)| match e {
        Element::RebarDetail(rd) if view.and_then(Value::as_str) == Some(rd.name.as_str()) || view.and_then(Value::as_u64) == Some(*id) => {
            Some((*id, rd.name.clone(), rd.scale))
        }
        _ => None,
    });
    if let Some((id, name, scale)) = detail {
        let d = sheet::draw_view(m, id, scale).ok_or_else(|| bad(c, format!("{name} has nothing to draw")))?;
        let info = with_notes(json!({"width": d.view.width, "height": d.view.height, "view": name, "kind": "rebar detail"}), &d.notes);
        return png_reply(c, p, render::png(&d)?, info);
    }
    // A detail view, by name or id: a fragment of a plan, a section or an elevation.
    let callout = m.elements.iter().find_map(|(id, e)| match e {
        Element::DetailView(v) if view.and_then(Value::as_str) == Some(v.name.as_str()) || view.and_then(Value::as_u64) == Some(*id) => {
            Some((*id, v.name.clone()))
        }
        _ => None,
    });
    if let Some((id, name)) = callout {
        let fitted = render::detail_fit(m, id, w, h);
        let kind = if m.plan_level(id).is_some() { "detail plan" } else { "detail section" };
        return match string(c, p, "path")? {
            Some(path) if ext(Path::new(&path)) == "svg" && m.plan_level(id).is_some() => {
                let d = render::detail(m, id, fitted);
                let path = PathBuf::from(path);
                write_plan(&d, &path)?;
                Ok(with_notes(json!({"path": path, "width": w, "height": h, "view": name, "kind": kind}), &d.notes))
            }
            _ if m.plan_level(id).is_some() => {
                let d = render::detail(m, id, fitted);
                png_reply(
                    c,
                    p,
                    render::png(&d).map_err(|e| bad(c, e))?,
                    with_notes(json!({"width": w, "height": h, "view": name, "kind": kind}), &d.notes),
                )
            }
            _ => {
                let (png, notes) = render::section_png_noted(m, id, fitted).map_err(|e| bad(c, e))?;
                png_reply(c, p, png, with_notes(json!({"width": w, "height": h, "view": name, "kind": kind}), &notes))
            }
        };
    }
    // A sheet, by number, name or id, unless a level is called that.
    let level = match view {
        None => true,
        Some(Value::String(n)) => m.levels().iter().any(|(_, l)| l.name == *n),
        Some(v) => v.as_u64().is_some_and(|id| m.level(id).is_some()),
    };
    let named = |id: &Id, sh: &Sheet| {
        view.and_then(Value::as_str).is_some_and(|n| n == sh.number || n == sh.name) || view.and_then(Value::as_u64) == Some(*id)
    };
    let paper_of = m.elements.iter().find_map(|(id, e)| match e {
        Element::Sheet(sh) if !level && named(id, sh) => Some((*id, sh.number.clone(), sh.paper()?)),
        _ => None,
    });
    if let Some((id, number, size)) = paper_of {
        let d = sheet::draw(m, id).ok_or_else(|| bad(c, format!("sheet {number} can't be drawn")))?;
        let info = with_notes(json!({"width": d.view.width, "height": d.view.height, "view": number, "kind": "sheet"}), &d.notes);
        if let Some(path) = string(c, p, "path")?.filter(|path| ext(Path::new(path)) == "pdf") {
            std::fs::write(&path, pdf::pdf(&[(&d, size)])).map_err(|e| bad(c, format!("{path}: {e}")))?;
            return Ok(with_notes(json!({"path": path, "view": info["view"], "kind": "sheet"}), &d.notes));
        }
        return png_reply(c, p, render::png(&d)?, info);
    }
    let (level, plan) = plan_param(c, m, p, "view")?;
    let plan = plan.unwrap_or(level);
    let name = m.view_name(plan).unwrap_or_default();
    let (d, kind) = match flag(c, p, "ceiling")? {
        true => (render::ceiling_plan(m, plan, w, h), "ceiling plan"),
        false => (render::plan(m, plan, w, h), "plan"),
    };
    match string(c, p, "path")? {
        Some(path) => {
            let path = PathBuf::from(path);
            write_plan(&d, &path)?;
            Ok(with_notes(json!({"path": path, "width": w, "height": h, "view": name, "kind": kind}), &d.notes))
        }
        None => {
            Ok(with_notes(json!({"pngBase64": base64(&render::png(&d)?), "width": w, "height": h, "view": name, "kind": kind}), &d.notes))
        }
    }
}

/// `reply` with what the drawing could not draw as asked (`notes`), when it could not.
pub(super) fn with_notes(mut reply: Value, notes: &[String]) -> Value {
    if !notes.is_empty() {
        reply["notes"] = json!(notes);
    }
    reply
}

pub(super) fn schedule(s: &mut Session, p: &Value) -> R {
    let c = "schedule";
    // A steel template is this same call, a schedule of bars, with its fields, filters and sort filled in where the call gives none.
    let template = choice(c, p, "template", &["steel_list", "steel_summary", "materials_summary"], "")?;
    if template == "materials_summary" {
        return quantities::materials_summary(s, p);
    }
    if !template.is_empty() {
        let m = &s.model;
        if string(c, p, "category")?.is_some_and(|k| category(&k) != "rebar") {
            return Err(bad(c, format!("`{template}` is a schedule of rebars")));
        }
        let host = if absent(p.get("host")) { None } else { Some(element_id(c, m, &p["host"])?) };
        let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
        let level = level.and_then(|l| match m.elements.get(l) {
            Some(Element::Level(l)) => Some(l.name.clone()),
            _ => None,
        });
        let t = crate::steel::template(m, template, host, level.as_deref(), choice(c, p, "show", &["count", "weight", "both"], "both")?);
        let mut q = p.as_object().cloned().unwrap_or_default();
        for key in ["template", "host", "level", "show"] {
            q.remove(key);
        }
        q.entry("name").or_insert_with(|| json!(t.name));
        q.insert("category".into(), json!("rebar"));
        q.entry("fields").or_insert_with(|| serde_json::to_value(&t.fields).unwrap_or_default());
        q.entry("filters").or_insert_with(|| serde_json::to_value(&t.filters).unwrap_or_default());
        q.entry("sort").or_insert_with(|| serde_json::to_value(&t.sort).unwrap_or_default());
        q.entry("grouped").or_insert_with(|| json!(true));
        return schedule(s, &Value::Object(q));
    }
    let m = &s.model;
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let cat = match string(c, p, "category")? {
        Some(k) if !schedule::categories().contains(&category(&k).as_str()) && category(&k) != schedule::MULTI => {
            return Err(bad(
                c,
                format!("`{k}` isn't a category schedules are of; there are: {}, {}", schedule::categories().join(", "), schedule::MULTI),
            ));
        }
        k => k.map(|k| category(&k)),
    };
    let builtin = schedule::builtin(name.as_deref(), cat.as_deref());
    let found = name.as_deref().and_then(|n| schedule::named(m, n)).or_else(|| builtin.and_then(|(_, n)| schedule::named(m, n)));
    let mut sc = match (found, builtin, &name, &cat) {
        (Some(id), ..) => match m.elements.get(id) {
            Some(Element::Schedule(sc)) => sc.clone(),
            _ => return Err(bad(c, format!("element {id} isn't a schedule"))),
        },
        (None, Some((of, n)), _, _) => Schedule { name: m.language.word(n).to_string(), of: of.to_string(), ..Schedule::default() },
        (None, None, Some(n), Some(k)) => Schedule { name: n.clone(), of: k.clone(), ..Schedule::default() },
        (None, None, Some(n), None) => return Err(bad(c, format!("there's no schedule `{n}`; a new one needs `category` too"))),
        (None, None, None, Some(k)) => Schedule { of: k.clone(), ..Schedule::default() },
        (None, None, None, None) => return Err(bad(c, "`name` or `category` is required")),
    };
    if let Some(k) = cat.as_deref().filter(|k| *k != category(&sc.of)) {
        return Err(bad(c, format!("`{}` schedules {}s, not {k}s; make another for those", sc.name, sc.of)));
    }
    // Each given, replaced whole: a field or a sort field by its name alone, or in full.
    let named = |key: &str, by: &str| -> Result<Option<Value>, String> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(list)) => {
                Ok(Some(Value::Array(list.iter().map(|v| if v.is_string() { json!({by: v}) } else { v.clone() }).collect())))
            }
            Some(v) => Err(bad(c, format!("`{key}` is a list, not {v}"))),
        }
    };
    fn read<T: serde::de::DeserializeOwned>(key: &str, v: Value) -> Result<T, String> {
        serde_json::from_value(v).map_err(|e| bad("schedule", format!("`{key}`: {e}")))
    }
    let mut changed = false;
    // A multi-category one's categories, as elements name theirs; `[]`, every built one.
    if let Some(v) = p.get("categories").filter(|v| !v.is_null()) {
        let given: Vec<String> = read("categories", v.clone())?;
        (sc.categories, changed) = (given.iter().map(|k| category(k)).collect(), true);
    }
    if let Some(v) = named("fields", "name")? {
        (sc.fields, changed) = (read("fields", v)?, true);
    }
    if let Some(v) = named("filters", "field")? {
        (sc.filters, changed) = (read("filters", v)?, true);
    }
    if let Some(v) = named("sort", "field")? {
        (sc.sort, changed) = (read("sort", v)?, true);
    }
    if let Some(v) = p.get("grouped").filter(|v| !v.is_null()) {
        (sc.grouped, changed) = (v.as_bool().ok_or_else(|| bad(c, format!("`grouped` is true or false, not {v}")))?, true);
    }
    // A new one is made whatever it's given.
    let changed = changed || (found.is_none() && builtin.is_none());
    let id = match (found, changed) {
        (Some(id), true) => {
            s.model_mut().elements.insert(id, Element::Schedule(sc.clone()));
            Some(id)
        }
        (None, true) if !sc.name.is_empty() => Some(s.model_mut().insert(Element::Schedule(sc.clone()))),
        (None, true) => None,
        (id, false) => id,
    };
    let m = &s.model;
    // Sound before its table is made; and a file only for one the model keeps.
    crate::schedule::check(m, &sc).map_err(|e| bad(c, e))?;
    let t = crate::schedule::table(m, &sc).map_err(|e| bad(c, e))?;
    if let Some(path) = string(c, p, "path")? {
        if changed {
            m.check().map_err(|e| bad(c, e))?;
        }
        // A workbook for a path ending .xlsx, else CSV.
        let bytes = if path.to_lowercase().ends_with(".xlsx") {
            let sheet = if sc.name.is_empty() { category(&sc.of) } else { sc.name.clone() };
            crate::schedule::to_xlsx(&t, &sheet)
        } else {
            crate::schedule::to_csv(&t).into_bytes()
        };
        std::fs::write(&path, bytes).map_err(|e| bad(c, format!("{path}: {e}")))?;
    }
    let columns: Vec<String> = t.columns.iter().map(|col| crate::schedule::heading(Units::Millimetres, col)).collect();
    let available: Vec<String> = crate::schedule::fields(m, &category(&sc.of)).into_iter().map(|(n, _)| n).collect();
    let mut out = json!({"id": id, "name": sc.name, "category": category(&sc.of), "columns": columns, "rows": t.rows, "elements": t.ids, "available": available});
    if category(&sc.of) == schedule::MULTI {
        out["categories"] = json!(schedule::listed(&sc));
    }
    if let Some(totals) = t.totals {
        out["totals"] = json!(totals);
    }
    Ok(out)
}

/// A takeoff's reply: what a `takeoff` or `refresh_takeoff` call returns.
pub(super) fn takeoff_reply(m: &Model, id: Option<Id>, sc: &Schedule, ev: &crate::takeoff::Eval) -> Value {
    let spec = sc.takeoff.clone().unwrap_or_default();
    let categories: Vec<String> = if spec.categories.is_empty() {
        crate::takeoff::CATEGORIES.iter().map(|c| (*c).to_string()).collect()
    } else {
        spec.categories.clone()
    };
    let table = ev.table();
    let columns: Vec<String> = table.columns.iter().map(|col| schedule::heading(m.units, col)).collect();
    json!({
        "id": id,
        "name": sc.name,
        "category": sc.category(),
        "categories": categories,
        "by": spec.by.name(),
        "waste": spec.waste,
        "columns": columns,
        "rows": ev.rows.iter().map(crate::takeoff::Row::json).collect::<Vec<Value>>(),
        "totals": ev.total(),
        "warnings": ev.warnings,
    })
}

/// The takeoff `id`, or the one named `name`, and its spec.
pub(super) fn found_takeoff(c: &str, m: &Model, p: &Value) -> Result<Option<(Id, Schedule)>, String> {
    let found = match p.get("id").filter(|v| !absent(Some(v))) {
        Some(v) => Some(element_id(c, m, v)?),
        None => string(c, p, "name")?.as_deref().and_then(|n| schedule::named(m, n)),
    };
    let Some(id) = found else { return Ok(None) };
    match m.elements.get(id) {
        Some(Element::Schedule(sc)) if sc.takeoff.is_some() => Ok(Some((id, sc.clone()))),
        Some(Element::Schedule(_)) => Err(bad(c, format!("element {id} is a schedule, not a material takeoff"))),
        Some(e) => Err(bad(c, format!("element {id} is a {}, not a material takeoff", e.category()))),
        None => Err(bad(c, format!("there's no element {id}"))),
    }
}

pub(super) fn takeoff(s: &mut Session, p: &Value) -> R {
    let c = "takeoff";
    only(c, p, &["id", "name", "category", "categories", "by", "waste", "level", "path"])?;
    let m = &s.model;
    let found = found_takeoff(c, m, p)?;
    let mut spec = found.as_ref().map(|(_, sc)| sc.takeoff.clone().unwrap_or_default()).unwrap_or_default();
    // What it counts: `category` names one, `categories` a list; none, all four, and on an existing takeoff what it has.
    let mut named: Option<Vec<String>> = None;
    if let Some(v) = p.get("categories").filter(|v| !absent(Some(v))) {
        let list = v
            .as_array()
            .filter(|a| a.len() <= crate::takeoff::CATEGORIES.len())
            .ok_or_else(|| bad(c, format!("`categories` is a list of up to {} names", crate::takeoff::CATEGORIES.len())))?;
        let mut out = Vec::new();
        for v in list {
            let k = v.as_str().map(category).filter(|k| crate::takeoff::CATEGORIES.contains(&k.as_str()));
            out.push(k.ok_or_else(|| bad(c, format!("`categories` takes {}, got {v}", crate::takeoff::CATEGORIES.join(", "))))?);
        }
        named = Some(out);
    }
    if let Some(k) = string(c, p, "category")? {
        let k = category(&k);
        if !crate::takeoff::CATEGORIES.contains(&k.as_str()) {
            return Err(bad(c, format!("`category` takes {}, got `{k}`", crate::takeoff::CATEGORIES.join(", "))));
        }
        if let Some(list) = &named
            && list.len() != 1
        {
            return Err(bad(c, "give `category` or `categories`, not both"));
        }
        named = Some(vec![k]);
    }
    if let Some(list) = named {
        spec.categories = list;
    }
    if let Some(by) = string(c, p, "by")? {
        spec.by = crate::takeoff::By::from_name(&by).ok_or_else(|| bad(c, format!("`by` is material, layer or type, not `{by}`")))?;
    }
    if let Some(waste) = num(c, p, "waste")? {
        if !(0.0..=crate::takeoff::MAX_WASTE).contains(&waste) {
            return Err(bad(c, format!("`waste` is a percent from 0 to {}, not {waste}", crate::takeoff::MAX_WASTE)));
        }
        spec.waste = waste;
    }
    if !absent(p.get("level")) {
        spec.level = Some(level_param(c, m, p, "level")?);
    }
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let mut sc = match &found {
        Some((_, sc)) => sc.clone(),
        None => {
            Schedule { name: name.clone().unwrap_or_else(|| crate::takeoff::free_name(m)), of: "takeoff".into(), ..Schedule::default() }
        }
    };
    if let Some(name) = name {
        sc.name = name;
    }
    if sc.name.trim().is_empty() {
        return Err(bad(c, "a takeoff needs a `name`"));
    }
    sc.takeoff = Some(spec.clone());
    let id = match found {
        Some((id, _)) => {
            s.model_mut().elements.insert(id, Element::Schedule(sc.clone()));
            id
        }
        None => s.model_mut().insert(Element::Schedule(sc.clone())),
    };
    let m = &s.model;
    schedule::check(m, &sc).map_err(|e| bad(c, e))?;
    let ev = crate::takeoff::eval(m, &spec).map_err(|e| bad(c, e))?;
    let path = string(c, p, "path")?;
    if let Some(path) = &path {
        bars::write_table(c, path, &ev.table(), &sc.name)?;
    }
    let mut out = takeoff_reply(m, Some(id), &sc, &ev);
    out["path"] = path.map_or(Value::Null, Value::String);
    Ok(out)
}

pub(super) fn refresh_takeoff(s: &mut Session, p: &Value) -> R {
    let c = "refresh_takeoff";
    only(c, p, &["id", "name", "path"])?;
    let name = string(c, p, "name")?;
    if p.get("id").is_none() && name.is_none() {
        return Err(bad(c, "`id` or `name` is required"));
    }
    let m = &s.model;
    let Some((id, sc)) = found_takeoff(c, m, p)? else {
        return Err(bad(c, "there's no such material takeoff; `takeoff` makes one"));
    };
    let Some(spec) = &sc.takeoff else {
        return Err(bad(c, format!("element {id} isn't a material takeoff")));
    };
    let ev = crate::takeoff::eval(m, spec).map_err(|e| bad(c, e))?;
    let path = string(c, p, "path")?;
    if let Some(path) = &path {
        bars::write_table(c, path, &ev.table(), &sc.name)?;
    }
    let mut out = takeoff_reply(m, Some(id), &sc, &ev);
    out["path"] = path.map_or(Value::Null, Value::String);
    Ok(out)
}

/// A list of category names, as `key` gives them: each as views draw it.
pub(super) fn drawn_categories(c: &str, p: &Value, key: &str) -> Result<Vec<String>, String> {
    let list = match p.get(key) {
        v if absent(v) => return Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= graphics::MAX_ENTRIES => a,
        Some(v) => return Err(bad(c, format!("`{key}` is a list of categories, [\"walls\", \"rooms\"…], not {v}"))),
        None => return Ok(Vec::new()),
    };
    list.iter()
        .map(|v| v.as_str().ok_or_else(|| bad(c, format!("`{key}`: {v} is not a category"))).and_then(|n| drawn_category(c, n)))
        .collect()
}

/// The category `given` names, if views draw it.
pub(super) fn drawn_category(c: &str, given: &str) -> Result<String, String> {
    let name = category(given);
    if graphics::drawn(&name) {
        Ok(name)
    } else {
        Err(bad(
            c,
            format!(
                "`{given}` isn't a category views draw; there are: {}",
                graphics::MODEL
                    .iter()
                    .chain(&graphics::ANNOTATION)
                    .chain(&graphics::SCANS)
                    .chain(&graphics::IMPORTED)
                    .copied()
                    .chain([graphics::COMPONENT])
                    .chain(graphics::SUBCATEGORIES.iter().map(|s| s.key))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ))
    }
}

/// A list of element ids, as `key` gives them: elements of the model that views draw.
pub(super) fn drawn_elements(c: &str, m: &Model, p: &Value, key: &str) -> Result<Vec<Guid>, String> {
    let list = match p.get(key) {
        v if absent(v) => return Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= graphics::MAX_ENTRIES => a,
        Some(v) => return Err(bad(c, format!("`{key}` is a list of element ids, not {v}"))),
        None => return Ok(Vec::new()),
    };
    list.iter()
        .map(|v| {
            serde_json::from_value::<Guid>(v.clone())
                .map_err(|_| bad(c, format!("`{key}`: {v} is not an element id or GUID")))
                .and_then(|id| drawn_element(c, m, id))
        })
        .collect()
}

/// `id`'s GUID if it's an element views draw.
pub(super) fn drawn_element(c: &str, m: &Model, id: impl Key) -> Result<Guid, String> {
    match m.elements.get(id) {
        None => Err(bad(c, format!("no element {id}"))),
        Some(e) if !graphics::drawn(e.category()) => {
            Err(bad(c, format!("element {} is a {}, and views don't draw those", m.shown(id), e.category())))
        }
        Some(_) => Ok(m.guid(id)),
    }
}

/// `over` merged into what `key` of `from` holds, as JSON Merge Patch does: the override that comes
/// of it.
pub(super) fn merged_override(c: &str, what: &str, from: Option<&Override>, patch: &Value) -> Result<Override, String> {
    let mut now = serde_json::to_value(from.cloned().unwrap_or_default()).unwrap_or_default();
    merge(&mut now, patch);
    serde_json::from_value(now).map_err(|e| bad(c, format!("{what}: {e}")))
}

/// The changes `p` asks of graphics `g`, made: hiding and showing categories and elements,
/// overrides, filters and the template to follow. Whether it changed any. A template's are its
/// categories' and its filters' alone.
pub(super) fn edit_graphics(c: &str, m: &Model, p: &Value, g: &mut Graphics, of_template: bool) -> Result<(), String> {
    let given = |k: &str| !absent(p.get(k));
    let views_own = ["hide_elements", "show_elements", "elements", "layers", "orientation"];
    if of_template && let Some(k) = views_own.iter().find(|k| given(k)).or(p.get("template").map(|_| &"template")) {
        return Err(bad(c, format!("`{k}` is a view's own; a template holds categories, filters, a phase and design options")));
    }
    // The template the view will follow once this call is done: one named, or none, in the same call, rules.
    let template_then = match p.get("template") {
        Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.clone()),
        _ => g.template.clone(),
    };
    let controlled = template_then.as_ref().and_then(|n| m.view_templates.get(n));
    let follows = |group: Group| controlled.filter(|t| t.controls.contains(&group)).map(|_| template_then.clone().unwrap_or_default());
    let touches_categories = ["hide", "show", "categories"].iter().any(|k| given(k));
    let touches_filters = given("filters");
    let touches_phase = p.get("phase").is_some() || p.get("phase_filter").is_some();
    let touches_options = given("options");
    if !flag(c, p, "reset")? {
        for (touches, group, what) in [
            (touches_categories, Group::Categories, "categories"),
            (touches_filters, Group::Filters, "filters"),
            (touches_phase, Group::Phase, "phase and phase filter"),
            (touches_options, Group::Options, "design options"),
            (p.get("background_grid").is_some(), Group::BackgroundGrid, "background grids"),
        ] {
            if touches && let Some(t) = follows(group) {
                return Err(bad(
                    c,
                    format!("its {what} follow view template `{t}`; change the template, or `template: null` to stop following it"),
                ));
            }
        }
    }
    if flag(c, p, "reset")? {
        *g = Graphics::default();
    }
    match p.get("orientation") {
        v if absent(v) => {}
        Some(Value::String(o)) if o == "project_north" || o == "project" => g.orientation = graphics::Orientation::ProjectNorth,
        Some(Value::String(o)) if o == "true_north" || o == "true" => g.orientation = graphics::Orientation::TrueNorth,
        Some(v) => return Err(bad(c, format!("`orientation` is project_north or true_north, not {v}"))),
        None => {}
    }
    if let Some(patch) = p.get("background_grid") {
        if patch.is_null() {
            g.background_grid = Default::default();
        } else if patch.is_object() {
            let mut now = serde_json::to_value(g.background_grid).map_err(|e| bad(c, e))?;
            merge(&mut now, patch);
            g.background_grid = serde_json::from_value(now).map_err(|e| bad(c, format!("background grid: {e}")))?;
        } else {
            return Err(bad(c, "`background_grid` is an object, or null to restore defaults"));
        }
    }
    for name in drawn_categories(c, p, "hide")? {
        let o = g.categories.entry(name).or_default();
        (o.hidden, o.shown) = (true, false);
    }
    // A subcategory off unless shown is shown by saying so.
    for name in drawn_categories(c, p, "show")? {
        let o = g.categories.entry(name.clone()).or_default();
        // Rooms are off in a 3D view unless shown there; shown, a plan draws them as it would.
        (o.hidden, o.shown) = (false, graphics::off_unless_shown(&name) || graphics::OFF_IN_3D.contains(&name.as_str()));
        g.categories.retain(|_, o| !o.is_empty());
    }
    for id in drawn_elements(c, m, p, "hide_elements")? {
        g.elements.entry(id).or_default().hidden = true;
    }
    for id in drawn_elements(c, m, p, "show_elements")? {
        if let Some(o) = g.elements.get_mut(&id) {
            o.hidden = false;
        }
        g.elements.retain(|_, o| !o.is_empty());
    }
    match p.get("categories") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= graphics::MAX_ENTRIES => {
            for (name, patch) in o {
                let name = drawn_category(c, name)?;
                let over = if patch.is_null() {
                    Override::default()
                } else {
                    merged_override(c, &format!("category `{name}`"), g.categories.get(&name), patch)?
                };
                if over.is_empty() {
                    g.categories.remove(&name)
                } else {
                    g.categories.insert(name, over)
                };
            }
        }
        Some(v) => return Err(bad(c, format!("`categories` is {{category: override}}, not {v}"))),
        None => {}
    }
    match p.get("layers") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= crate::cad::MAX_CADS => {
            for (cad, hidden) in o {
                let Some(drawing) = m.cads.get(cad) else {
                    return Err(bad(c, format!("`layers`: the project has no CAD drawing `{cad}` (see `elements` of category cadimport)")));
                };
                let names: BTreeSet<String> = match hidden {
                    Value::Null => BTreeSet::new(),
                    Value::Array(a) if a.len() <= crate::model::MAX_HIDDEN => a
                        .iter()
                        .map(|v| {
                            v.as_str().map(str::to_string).ok_or_else(|| bad(c, format!("`layers`: `{cad}` lists layers by name, not {v}")))
                        })
                        .collect::<Result<_, _>>()?,
                    v => return Err(bad(c, format!("`layers`: `{cad}` is a list of the layers to hide, or null, not {v}"))),
                };
                if let Some(n) = names.iter().find(|n| !drawing.dxf().layers.iter().any(|l| &l.name == *n)) {
                    return Err(bad(c, format!("`layers`: `{cad}` has no layer `{n}` (see `cad_layers`)")));
                }
                if names.is_empty() {
                    g.layers.remove(cad);
                } else {
                    g.layers.insert(cad.clone(), names);
                }
            }
        }
        Some(v) => return Err(bad(c, format!("`layers` is {{drawing: [layer, …] | null}}, not {v}"))),
        None => {}
    }
    match p.get("elements") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= graphics::MAX_ENTRIES => {
            for (key, patch) in o {
                let id = Guid::parse(key).ok_or_else(|| bad(c, format!("`elements`: `{key}` is not an element id or GUID")))?;
                let id = drawn_element(c, m, id)?;
                let over = if patch.is_null() {
                    Override::default()
                } else {
                    merged_override(c, &format!("element {}", m.shown(id)), g.elements.get(&id), patch)?
                };
                if over.is_empty() {
                    g.elements.remove(&id)
                } else {
                    g.elements.insert(id, over)
                };
            }
        }
        Some(v) => return Err(bad(c, format!("`elements` is {{id: override}}, not {v}"))),
        None => {}
    }
    match p.get("filters") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= graphics::MAX_APPLIED => {
            g.filters = a
                .iter()
                .map(|f| serde_json::from_value(f.clone()).map_err(|e| bad(c, format!("filter {f}: {e}"))))
                .collect::<Result<_, _>>()?;
        }
        Some(v) => {
            return Err(bad(
                c,
                format!("`filters` is [{{filter, hidden?, projection?, cut?, …}}, …] (up to {}), not {v}", graphics::MAX_APPLIED),
            ));
        }
        None => {}
    }
    match p.get("template") {
        None => {}
        Some(Value::Null) => g.template = None,
        Some(Value::String(n)) => g.template = Some(n.clone()),
        Some(v) => return Err(bad(c, format!("`template` is a view template's name, or null, not {v}"))),
    }
    // The phase it shows, and its phase filter: a name, or null for the last, and for every status as its category.
    for (key, slot) in [("phase", &mut g.phase), ("phase_filter", &mut g.phase_filter)] {
        match p.get(key) {
            None => {}
            Some(Value::Null) => *slot = None,
            Some(Value::String(n)) => *slot = Some(n.clone()),
            Some(v) => return Err(bad(c, format!("`{key}` is a name, or null, not {v}"))),
        }
    }
    // The design option it shows of each set, null taking a choice back.
    match p.get("options") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= phasing::MAX_OPTION_SETS => {
            for (set, option) in o {
                match option {
                    Value::Null => {
                        g.options.remove(set);
                    }
                    Value::String(n) => {
                        g.options.insert(set.clone(), n.clone());
                    }
                    v => return Err(bad(c, format!("`options`: set `{set}`'s option is a name, or null, not {v}"))),
                }
            }
        }
        Some(v) => return Err(bad(c, format!("`options` is {{set: option}}, not {v}"))),
        None => {}
    }
    Ok(())
}

/// A view's settings as the `graphics` command and the `template` command tell them: the
/// categories hidden and overridden, and the filters applied.
pub(super) fn graphics_reply(g: &Graphics) -> Value {
    let hidden: Vec<&String> = g.categories.iter().filter(|(_, o)| o.hidden).map(|(k, _)| k).collect();
    json!({
        "hidden": hidden, "categories": g.categories, "filters": g.filters, "layers": g.layers,
        "phase": g.phase, "phase_filter": g.phase_filter, "options": g.options,
        "scale": g.scale, "detail": g.detail, "visual_style": g.style,
        "background_grid": g.background_grid, "orientation": g.orientation,
    })
}

pub(super) fn view_graphics(s: &mut Session, p: &Value) -> R {
    let c = "graphics";
    let is_3d = matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when something first changes in it; asking after it, or changing nothing, makes none.
    let mut view = if is_3d { s.model.default_3d() } else { Some(view_param(c, &s.model, p, false)?) };
    let m = &s.model;
    let was = match view {
        Some(v) => graphics::graphics_of(m, v)
            .cloned()
            .ok_or_else(|| bad(c, format!("{} isn't a plan, a section, an elevation or a 3D view", view_title(m, v))))?,
        None => Graphics::default(),
    };
    let mut g = was.clone();
    edit_graphics(c, m, p, &mut g, false)?;
    if g != was
        && let Some(v) = view
    {
        not_dependent(c, m, v, "graphics")?;
    }
    if g != was {
        // ponytail: checked here too so a refusal names the command, and `Model::check` the rest.
        g.check(&s.model).map_err(|e| bad(c, e))?;
        let v = match view {
            Some(v) => v,
            None => s.model_mut().insert(Element::View3D(View3D::default_view())),
        };
        set_graphics(s.model_mut(), v, g.clone());
        view = Some(v);
    }
    let m = &s.model;
    let in_force = g.resolved(m);
    let mut reply = graphics_reply(&in_force);
    let controlled: Vec<Group> =
        g.template.as_ref().and_then(|n| m.view_templates.get(n)).map(|t| t.controls.iter().copied().collect()).unwrap_or_default();
    reply["view"] = json!(view);
    reply["name"] = json!(view.and_then(|v| m.view_name(v)).unwrap_or("{3D}"));
    // Elements by their ids, as the command takes them.
    reply["hidden_elements"] = json!(g.elements.iter().filter(|(_, o)| o.hidden).filter_map(|(g, _)| m.elements.id(g)).collect::<Vec<_>>());
    reply["elements"] = json!(g.elements.iter().filter_map(|(g, o)| Some((m.elements.id(g)?.to_string(), o))).collect::<BTreeMap<_, _>>());
    reply["template"] = json!(g.template);
    reply["controlled"] = json!(controlled);
    Ok(reply)
}

/// ` (there are: a, b)`, or nothing when there are none.
pub(super) fn known_names(names: &[&str]) -> String {
    if names.is_empty() { String::new() } else { format!(" (there are: {})", names.join(", ")) }
}

/// View `view`'s graphics, set.
/// How far a section box fitted round the model stands off it, mm.
pub(super) const SECTION_BOX_ROOM: f64 = 300.0;

pub(super) fn section_box(s: &mut Session, p: &Value) -> R {
    let c = "section_box";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when its box is first set, as when its graphics first change.
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has a section box", view_title(m, v))));
        }
        Some(v)
    };
    let was = view.and_then(|v| match m.elements.get(v) {
        Some(Element::View3D(v3)) => v3.section_box,
        _ => None,
    });
    let corner = |key: &str| -> Result<Option<[f64; 3]>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(v) => serde_json::from_value::<[f64; 3]>(v.clone())
                .map(Some)
                .map_err(|_| bad(c, format!("`{key}`, a corner of the section box, is [x, y, z] in mm, not {v}"))),
            None => Ok(None),
        }
    };
    let (min, max) = (corner("min")?, corner("max")?);
    let on = match p.get("on") {
        v if absent(v) => true,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`on` must be true or false, got {v}"))),
        None => true,
    };
    let (min, max) = match (was, min, max) {
        (_, Some(lo), Some(hi)) => (lo, hi),
        (Some(b), lo, hi) => (lo.unwrap_or(b.min), hi.unwrap_or(b.max)),
        (None, lo, hi) => {
            let (flo, fhi) = m
                .model_box()
                .ok_or_else(|| bad(c, "there's nothing in the project to fit a section box round: give its `min` and `max`"))?;
            let room = |v: [f64; 3], k: f64| v.map(|x| x + k * SECTION_BOX_ROOM);
            (lo.unwrap_or(room(flo, -1.0)), hi.unwrap_or(room(fhi, 1.0)))
        }
    };
    let b = SectionBox { min, max, on };
    let v = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
        v3.section_box = Some(b);
    }
    Ok(json!({"view": v, "on": b.on, "min": b.min, "max": b.max}))
}

pub(super) fn perspective(s: &mut Session, p: &Value) -> R {
    let c = "perspective";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when it's first turned, as when its graphics first change.
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view is seen in perspective", view_title(m, v))));
        }
        Some(v)
    };
    let was = view.and_then(|v| match m.elements.get(v) {
        Some(Element::View3D(v3)) => v3.perspective,
        _ => None,
    });
    let on = match p.get("on") {
        v if absent(v) => true,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`on` must be true or false, got {v}"))),
        None => true,
    };
    let lens = num(c, p, "lens")?.or(was.map(|w| w.lens)).unwrap_or(view3d::LENS);
    let v = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    let set = Perspective { lens, on };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
        v3.perspective = Some(set);
    }
    Ok(json!({"view": v, "on": on, "lens": lens}))
}

pub(super) fn graphic_display_options(s: &mut Session, p: &Value) -> R {
    let c = "graphic_display_options";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when its options first change, as when its graphics first change.
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has graphic display options", view_title(m, v))));
        }
        Some(v)
    };
    let was = view
        .and_then(|v| match m.elements.get(v) {
            Some(Element::View3D(v3)) => Some(v3.display),
            _ => None,
        })
        .unwrap_or_default();
    let on = |key: &str| match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
        None => Ok(None),
    };
    let most = view3d::MAX_SILHOUETTE;
    let silhouette = match p.get("silhouette") {
        v if absent(v) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|px| px.fract() == 0.0 && (0.0..=f64::from(most)).contains(px))
                .map(|px| px as u32)
                .ok_or_else(|| bad(c, format!("`silhouette` is how many px wide the outline is, a whole number 0 to {most}, got {v}")))?,
        ),
        None => None,
    };
    let now = view3d::DisplayOptions {
        edges: on("edges")?.unwrap_or(was.edges),
        silhouette: silhouette.unwrap_or(was.silhouette),
        ambient_shadows: on("ambient_shadows")?.unwrap_or(was.ambient_shadows),
    };
    let view = match view {
        None if now != was => Some(s.model_mut().insert(Element::View3D(View3D::default_view()))),
        v => v,
    };
    if let (true, Some(v)) = (now != was, view)
        && let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v)
    {
        v3.display = now;
    }
    Ok(json!({"view": view, "edges": now.edges, "silhouette": now.silhouette, "ambient_shadows": now.ambient_shadows}))
}

pub(super) fn background(s: &mut Session, p: &Value) -> R {
    use view3d::background::{Background, Fill, Fit, GROUND, HAZE, KINDS, MAX_STOPS, SKY, Stop};
    let c = "background";
    only(c, p, &["view", "kind", "color", "top", "bottom", "stops", "path", "picture", "fit", "ground"])?;
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has a background", view_title(m, v))));
        }
        Some(v)
    };
    let was = view
        .and_then(|v| match m.elements.get(v) {
            Some(Element::View3D(v3)) => Some(v3.background.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let col = |key: &str, v: &Value| colour(v).ok_or_else(|| bad(c, format!("`{key}` is a colour, \"#rrggbb\" or [r, g, b], not {v}")));
    // The ground under the horizon: a colour, or false (or null) for none; left out, as it was.
    let ground = match p.get("ground") {
        None => was.ground,
        Some(Value::Null | Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(was.ground.unwrap_or(GROUND)),
        Some(v) => Some(col("ground", v)?),
    };
    let kind = string(c, p, "kind")?;
    if kind.is_none()
        && let Some(k) = ["color", "top", "bottom", "stops", "path", "picture", "fit"].iter().find(|k| !absent(p.get(**k)))
    {
        return Err(bad(c, format!("`{k}` goes with a `kind`: one of {}", KINDS.join(", "))));
    }
    // What it had of each colour, else a sky's and a ground's.
    let (top0, bottom0) = match &was.fill {
        Fill::Solid { color } => (*color, *color),
        Fill::TwoColor { top, bottom } => (*top, *bottom),
        _ => (SKY, GROUND),
    };
    let given = |key: &str, or: [u8; 3]| -> Result<[u8; 3], String> {
        match p.get(key) {
            v if absent(v) => Ok(or),
            Some(v) => col(key, v),
            None => Ok(or),
        }
    };
    let unused = |kind: &str, keys: &[&str]| -> Result<(), String> {
        match keys.iter().find(|k| !absent(p.get(**k))) {
            Some(k) => Err(bad(c, format!("`{k}` isn't a {kind} background's"))),
            None => Ok(()),
        }
    };
    let mut picture = None;
    let fill = match kind.as_deref() {
        None => was.fill.clone(),
        Some("none") => {
            unused("none", &["color", "top", "bottom", "stops", "path", "picture", "fit"])?;
            Fill::None
        }
        Some("solid") => {
            unused("solid", &["top", "bottom", "stops", "path", "picture", "fit"])?;
            Fill::Solid { color: given("color", top0)? }
        }
        Some("two_color") => {
            unused("two_color", &["color", "stops", "path", "picture", "fit"])?;
            Fill::TwoColor { top: given("top", top0)?, bottom: given("bottom", bottom0)? }
        }
        Some("gradient") => {
            unused("gradient", &["color", "top", "bottom", "path", "picture", "fit"])?;
            let stops = match p.get("stops") {
                v if absent(v) => match &was.fill {
                    Fill::Gradient { stops } => stops.clone(),
                    _ => vec![Stop { at: 0.0, color: SKY }, Stop { at: 50.0, color: HAZE }, Stop { at: 100.0, color: GROUND }],
                },
                Some(Value::Array(a)) if !a.is_empty() && a.len() <= MAX_STOPS => {
                    a.iter()
                        .map(|v| {
                            let (at, colour_v) = match v {
                                Value::Array(pair) if pair.len() == 2 => (&pair[0], &pair[1]),
                                Value::Object(o) if o.len() == 2 => {
                                    (o.get("at").unwrap_or(&Value::Null), o.get("color").unwrap_or(&Value::Null))
                                }
                                _ => return Err(bad(c, format!("a stop is [percent, colour] or {{at, color}}, not {v}"))),
                            };
                            let at = at.as_f64().filter(|x| (0.0..=100.0).contains(x)).ok_or_else(|| {
                                bad(c, format!("a stop's place is a percent from 0 (the top) to 100 (the bottom), not {at}"))
                            })?;
                            Ok(Stop { at, color: col("stops", colour_v)? })
                        })
                        .collect::<Result<Vec<_>, _>>()?
                }
                Some(v) => return Err(bad(c, format!("`stops` is a list of 1 to {MAX_STOPS} [percent, colour], not {v}"))),
                None => Vec::new(),
            };
            Fill::Gradient { stops }
        }
        Some("image") => {
            unused("image", &["color", "top", "bottom", "stops"])?;
            let fit = match string(c, p, "fit")? {
                None => match &was.fill {
                    Fill::Image { fit, .. } => *fit,
                    _ => Fit::Fill,
                },
                Some(f) => Fit::named(&f).ok_or_else(|| bad(c, format!("`fit` is fill, fit or stretch, not `{f}`")))?,
            };
            let id = match (string(c, p, "path")?, string(c, p, "picture")?) {
                (Some(_), Some(_)) => return Err(bad(c, "give `path`, a PNG or JPEG file, or `picture`, one the project holds; not both")),
                (Some(path), None) => {
                    if ext(std::path::Path::new(&path)) == "pdf" {
                        return Err(bad(c, "a background is a PNG or JPEG picture, not a PDF"));
                    }
                    let (pic, _) = read_picture(c, s, &path, None)?;
                    let id = pic.id();
                    picture = Some(pic);
                    id
                }
                (None, Some(id)) if m.images.contains_key(&id) && !m.pdfs.contains_key(&id) => id,
                (None, Some(id)) => return Err(bad(c, format!("the project holds no picture `{id}`"))),
                (None, None) => match &was.fill {
                    Fill::Image { picture, .. } => picture.clone(),
                    _ => return Err(bad(c, "an image background needs `path`, a PNG or JPEG file, or `picture`, one the project holds")),
                },
            };
            Fill::Image { picture: id, fit }
        }
        Some(other) => return Err(bad(c, format!("`kind` is one of {}, not `{other}`", KINDS.join(", ")))),
    };
    let now = Background { fill, ground };
    let said = |b: &Background| json!({"view": view, "background": b});
    if now == was && picture.is_none() {
        return Ok(said(&now));
    }
    let model = s.model_mut();
    if let Some(pic) = picture {
        model.images.entry(pic.id()).or_insert(pic);
    }
    let view = match view {
        Some(v) => v,
        None => model.insert(Element::View3D(View3D::default_view())),
    };
    if let Some(Element::View3D(v3)) = model.elements.get_mut(view) {
        v3.background = now.clone();
    }
    Ok(json!({"view": view, "background": now}))
}

/// `[x, y, z]` in mm within the model's limits, or an error naming `key`.
pub(super) fn point3_req(c: &str, p: &Value, key: &str) -> Result<[f64; 3], String> {
    match p.get(key) {
        v if absent(v) => Err(bad(c, format!("`{key}` [x, y, z] is required"))),
        Some(v) => point3(v).ok_or_else(|| bad(c, format!("`{key}` must be a point [x, y, z] in mm, got {v}"))),
        None => Err(bad(c, format!("`{key}` [x, y, z] is required"))),
    }
}

pub(super) fn camera(s: &mut Session, p: &Value) -> R {
    let c = "camera";
    let m = &s.model;
    let eye_given = !absent(p.get("eye"));
    let target_given = !absent(p.get("target"));
    let view = p.get("view");
    let named_view = !absent(view);
    // The default 3D view asked for by name: it is made when it's first given a camera, as when its perspective is first
    // turned; nothing exists yet to look up.
    let default_3d = matches!(view, Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // With a view and none of eye, target or lens, this reads the camera; it needs the view to exist. Otherwise the view is
    // where the camera goes: given, a new default `{3D}`, or a new camera view made below.
    let v = match view {
        Some(_) if named_view && !default_3d => {
            let id = view_param(c, m, p, false)?;
            if !matches!(m.elements.get(id), Some(Element::View3D(_))) {
                return Err(bad(c, format!("{} isn't a 3D view; a camera goes on a 3D view", view_title(m, id))));
            }
            Some(id)
        }
        Some(_) if named_view && default_3d => m.default_3d(),
        _ => None,
    };
    let reading = named_view && !eye_given && !target_given && absent(p.get("lens"));
    // A point given must be a point, by its name; one left out stays as the view has it (below).
    let eye = if eye_given { Some(point3_req(c, p, "eye")?) } else { None };
    let target = if target_given { Some(point3_req(c, p, "target")?) } else { None };
    let lens = num(c, p, "lens")?;
    let was = v.and_then(|id| match m.elements.get(id) {
        Some(Element::View3D(v3)) => v3.perspective.filter(|p| p.on).map(|p| p.lens),
        _ => None,
    });
    // Read: the camera as the view has it, with what its perspective says. Reading makes nothing: the default `{3D}`
    // before anything made it reads as a view with no camera yet.
    if reading {
        let (cam, pers, name) = match v.and_then(|id| m.elements.get(id)) {
            Some(Element::View3D(v3)) => (v3.camera, v3.perspective.map(|p| (p.on, p.lens)), v3.name.clone()),
            _ => (None, None, "{3D}".to_string()),
        };
        let (on, lens) = pers.unwrap_or((false, lens.unwrap_or(view3d::LENS)));
        return Ok(
            json!({"view": v, "name": name, "eye": cam.map(|c| c.eye), "target": cam.map(|c| c.target), "lens": lens, "perspective": on}),
        );
    }
    // Set: the points kept from the camera the view has when they are not given, so a lens alone (or one point) changes
    // just that; a view without a camera yet needs both. The eye is never on the target.
    let kept = v.and_then(|id| match m.elements.get(id) {
        Some(Element::View3D(v3)) => v3.camera,
        _ => None,
    });
    let (Some(eye), Some(target)) = (eye.or(kept.map(|k| k.eye)), target.or(kept.map(|k| k.target))) else {
        return Err(bad(c, "`eye` and `target` [x, y, z] are both required to set a camera"));
    };
    let across = (0..3).map(|k| eye[k] - target[k]).fold(0.0, |acc, d| acc + d * d).sqrt();
    if across <= TOL {
        return Err(bad(c, "the eye is on the target; give the camera two points a little apart"));
    }
    // Set: the lens kept from the view it lands on when not given.
    let lens = lens.or(was).unwrap_or(view3d::LENS);
    if !(view3d::MIN_LENS..=view3d::MAX_LENS).contains(&lens) {
        let (lo, hi) = (view3d::MIN_LENS, view3d::MAX_LENS);
        return Err(bad(c, format!("a {lens} mm lens is no camera's; a camera's lens is {lo} to {hi} mm")));
    }
    let set = crate::model::ViewCamera { eye, target };
    let id = match v {
        Some(id) => id,
        // The default `{3D}` when asked for and not made yet keeps its own name; a new camera view is named by number.
        None if default_3d => s.model_mut().insert(Element::View3D(View3D { camera: Some(set), ..View3D::default_view() })),
        None => {
            let name = match string(c, p, "name")? {
                Some(n) => n,
                None => s.model.free_view_name(s.model.language.word("Camera"), true),
            };
            s.model_mut().insert(Element::View3D(View3D { name, camera: Some(set), ..View3D::default_view() }))
        }
    };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(id) {
        v3.camera = Some(set);
        v3.perspective = Some(Perspective { lens, on: true });
    }
    Ok(json!({"view": id, "id": id, "name": s.model.view_name(id), "eye": eye, "target": target, "lens": lens, "perspective": true}))
}

pub(super) fn work_plane(s: &mut Session, p: &Value) -> R {
    let c = "work_plane";
    only(c, p, &["view", "level", "offset", "points", "surface", "name", "ref_plane", "dissociate"])?;
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has a work plane to set", view_title(m, v))));
        }
        Some(v)
    };
    let offset = num(c, p, "offset")?;
    let points = match p.get("points") {
        v if absent(v) => None,
        Some(v) => Some(
            serde_json::from_value::<[[f64; 3]; 3]>(v.clone())
                .map_err(|_| bad(c, format!("`points` are three points [[x, y, z], [x, y, z], [x, y, z]] in mm, not {v}")))?,
        ),
        None => None,
    };
    let surface = match p.get("surface") {
        v if absent(v) => None,
        Some(v) => Some(serde_json::from_value::<Surface>(v.clone()).map_err(|e| {
            bad(c, format!("`surface` is {{point: [x, y, z], normal: [x, y, z]}}, a point of it in mm and the way it faces: {e}"))
        })?),
        None => None,
    };
    let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    // By name, as the Work Plane dialog's Name lists them; a reference plane of the project by name, id or GUID.
    let named = string(c, p, "name")?.map(|n| crate::workplane::by_name(m, &n).map_err(|e| bad(c, e))).transpose()?;
    let ref_plane = match p.get("ref_plane") {
        v if absent(v) => None,
        Some(v) => {
            let id = match v {
                Value::String(n) if Guid::parse(n).is_none() => m
                    .rare("refplane")
                    .into_iter()
                    .find(|id| matches!(m.elements.get(*id), Some(Element::RefPlane(rp)) if rp.name == *n))
                    .ok_or_else(|| bad(c, format!("no reference plane named `{n}`")))?,
                v => element_id(c, m, v)?,
            };
            match m.elements.get(id) {
                Some(Element::RefPlane(_)) => Some(m.guid(id)),
                Some(e) => return Err(bad(c, format!("`ref_plane`: {} {id} isn't a reference plane", e.category()))),
                None => return Err(bad(c, format!("no element {id}"))),
            }
        }
        None => None,
    };
    let dissociate = flag(c, p, "dissociate")?;
    let given = [level.is_some(), points.is_some(), surface.is_some(), named.is_some(), ref_plane.is_some()];
    if given.iter().filter(|g| **g).count() > 1 {
        return Err(bad(c, "give only one of `level`, `points`, `surface`, `name` and `ref_plane`: a work plane is on one of them"));
    }
    if dissociate && given.iter().any(|g| *g) {
        return Err(bad(c, "`dissociate` keeps the work plane where it is: give it without a new plane"));
    }
    let plane = if dissociate {
        let now = m.work_plane(view);
        let Some(wp) = now.dissociated(m) else {
            return Err(bad(
                c,
                format!("the work plane, {}, follows no reference plane: there's nothing to dissociate it from", now.name(m)),
            ));
        };
        Some(WorkPlane { offset: offset.unwrap_or(wp.offset), ..wp })
    } else if let Some(wp) = named {
        Some(WorkPlane { offset: offset.unwrap_or(0.0), ..wp })
    } else if let Some(g) = ref_plane {
        Some(WorkPlane { ref_plane: Some(g), offset: offset.unwrap_or(0.0), ..WorkPlane::default() })
    } else if level.is_some() || points.is_some() || surface.is_some() {
        Some(WorkPlane { level, offset: offset.unwrap_or(0.0), points: points.map(Box::new), surface, ref_plane: None })
    } else {
        offset.map(|offset| WorkPlane { offset, ..m.work_plane(view) })
    };
    let resolved = plane.as_ref().map_or_else(|| m.work_plane(view).resolve(m), |wp| wp.resolve(m)).map_err(|e| bad(c, e))?;
    let v = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
        v3.work_plane = plane;
    }
    // On a reference plane, its snapshot where it is now, as after every command.
    s.model_mut().settle_work_planes();
    let wp = s.model.work_plane(Some(v));
    let level = wp.level.and_then(|g| s.model.elements.id(g));
    let ref_plane = wp.ref_plane.and_then(|g| s.model.elements.id(g));
    let z = resolved.over_plan().map(|p| p.z);
    Ok(json!({
        "view": v, "name": wp.name(&s.model), "level": level, "ref_plane": ref_plane, "offset": wp.offset, "points": wp.points,
        "surface": wp.surface, "origin": resolved.origin, "normal": resolved.normal, "z": z, "slope": resolved.slope(),
    }))
}

pub(super) fn set_graphics(m: &mut Model, view: impl Key, g: Graphics) {
    if let Some(slot) = m.elements.get_mut(view).and_then(graphics::graphics_mut) {
        *slot = g;
    }
}

pub(super) fn view_template(s: &mut Session, p: &Value) -> R {
    let c = "template";
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    if flag(c, p, "delete")? {
        let m = s.model_mut();
        if m.view_templates.remove(&name).is_none() {
            return Err(bad(c, format!("there's no view template `{name}`")));
        }
        // Its views keep their own settings; they follow nothing now.
        for g in m.elements.values_mut().filter_map(graphics::graphics_mut) {
            if g.template.as_ref() == Some(&name) {
                g.template = None;
            }
        }
        return Ok(json!({"name": name, "deleted": true}));
    }
    let m = &s.model;
    let was = m.view_templates.get(&name).cloned();
    let keys = [
        "from",
        "like",
        "kind",
        "controls",
        "view_range",
        "hide",
        "show",
        "categories",
        "filters",
        "reset",
        "hide_elements",
        "show_elements",
        "elements",
        "phase",
        "phase_filter",
        "options",
        "scale",
        "detail",
        "visual_style",
        "background_grid",
    ];
    let makes = keys.iter().any(|k| !absent(p.get(k))) || p.get("template").is_some();
    if was.is_none() && !makes {
        let there: Vec<&str> = m.view_templates.keys().map(String::as_str).collect();
        return Err(bad(
            c,
            format!("there's no view template `{name}`; make one with `from` (a view), or `controls`{}", known_names(&there)),
        ));
    }
    let mut t = match (&was, name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => m.view_templates.get(&like).cloned().ok_or_else(|| {
            let there: Vec<&str> = m.view_templates.keys().map(String::as_str).collect();
            bad(c, format!("there's no view template `{like}` to start from{}", known_names(&there)))
        })?,
        (None, None) => ViewTemplate { controls: Group::ALL.into_iter().collect(), ..ViewTemplate::default() },
    };
    match p.get("kind") {
        None => {}
        Some(Value::Null) => t.kind = None,
        Some(v) => {
            t.kind = Some(
                serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, format!("`kind` is plan, section or 3d, or null for any, not {v}")))?,
            );
        }
    }
    // Made from a view: what its graphics and its plan's view range are now.
    if !absent(p.get("from")) {
        let view = view_param(c, m, &json!({"view": p["from"]}), false)?;
        let own = graphics::graphics_of(m, view).ok_or_else(|| {
            bad(c, format!("{} isn't a plan, a section, an elevation or a 3D view; templates are made from those", view_title(m, view)))
        })?;
        let resolved = own.resolved(m);
        t.graphics = Graphics {
            categories: resolved.categories.clone(),
            filters: resolved.filters.clone(),
            phase: resolved.phase.clone(),
            phase_filter: resolved.phase_filter.clone(),
            options: resolved.options.clone(),
            scale: resolved.scale,
            detail: resolved.detail,
            style: resolved.style,
            background_grid: resolved.background_grid,
            ..Graphics::default()
        };
        t.view_range = match m.elements.get(view) {
            // Measured from the view's own level where it names one: a template serves every storey.
            Some(Element::Level(_) | Element::PlanView(_)) => {
                let level = m.plan_level(view).map(|l| m.guid(l)).unwrap_or_default();
                Some(crate::view_range::relative(m, level, &m.view_range_of(view)))
            }
            _ => None,
        };
        t.kind = m.elements.get(view).and_then(graphics::ViewKind::of);
    }
    match p.get("controls") {
        v if absent(v) => {}
        Some(v) => {
            t.controls = serde_json::from_value(v.clone()).map_err(|e| {
                bad(
                    c,
                    format!(
                        "`controls` is a list of what it controls: {}: {e}",
                        Group::ALL.map(|g| serde_json::to_string(&g).unwrap_or_default()).join(", ")
                    ),
                )
            })?;
        }
        None => {}
    }
    match p.get("view_range") {
        v if absent(v) => {}
        Some(v @ Value::Object(_)) => {
            let mut now = serde_json::to_value(t.view_range.unwrap_or_default()).unwrap_or_default();
            merge(&mut now, v);
            t.view_range = Some(serde_json::from_value(now).map_err(|e| bad(c, format!("`view_range`: {e}")))?);
        }
        Some(v) => {
            return Err(bad(
                c,
                format!("`view_range` is {{top?, cut?, bottom?, depth?}} in mm and {{top_from?, bottom_from?, depth_from?}}, not {v}"),
            ));
        }
        None => {}
    }
    edit_graphics(c, m, p, &mut t.graphics, true)?;
    if let Some(scale) = scale_param(c, p)? {
        t.graphics.scale = Some(scale);
    }
    t.graphics.detail = detail_param(c, p)?.unwrap_or(t.graphics.detail);
    t.graphics.style = style_param(c, p, "visual_style")?.unwrap_or(t.graphics.style);
    if was.as_ref() != Some(&t) {
        s.model_mut().view_templates.insert(name.clone(), t.clone());
        t.check(&s.model).map_err(|e| bad(c, e))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            let m = s.model_mut();
            if m.view_templates.contains_key(&to) {
                return Err(bad(c, format!("there's already a view template `{to}`")));
            }
            m.view_templates.remove(&name);
            m.view_templates.insert(to.clone(), t.clone());
            rename_entry(m, &LibKind::ViewTemplate, &name, &to);
            to
        }
        _ => name,
    };
    let m = &s.model;
    let mut reply = graphics_reply(&t.graphics);
    reply["name"] = json!(name);
    reply["kind"] = json!(t.kind);
    reply["controls"] = json!(t.controls);
    reply["view_range"] = json!(t.view_range);
    reply["views"] = json!(
        m.elements
            .iter()
            .filter(|(_, e)| graphics::graphics_of_element(e).is_some_and(|g| g.template.as_ref() == Some(&name)))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
    );
    Ok(reply)
}

pub(super) fn view_filter(s: &mut Session, p: &Value) -> R {
    let c = "filter";
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    if flag(c, p, "delete")? {
        let m = s.model_mut();
        if m.view_filters.remove(&name).is_none() {
            return Err(bad(c, format!("there's no view filter `{name}`")));
        }
        for e in m.elements.values_mut() {
            if let Some(g) = graphics::graphics_mut(e) {
                g.filters.retain(|a| a.filter != name);
            }
        }
        for t in m.view_templates.values_mut() {
            t.graphics.filters.retain(|a| a.filter != name);
        }
        return Ok(json!({"name": name, "deleted": true}));
    }
    let was = s.model.view_filters.get(&name).cloned();
    let mut f = was.clone().unwrap_or_default();
    match p.get("categories") {
        v if absent(v) => {
            if was.is_none() {
                return Err(bad(c, "a new filter needs `categories`, [\"walls\", \"doors\"…]"));
            }
        }
        Some(Value::Array(a)) if a.len() <= 32 => {
            f.categories = a
                .iter()
                .map(|v| {
                    let given = v.as_str().ok_or_else(|| bad(c, format!("`categories`: {v} is not a category")))?;
                    let name = category(given);
                    if schedule::categories().contains(&name.as_str()) {
                        Ok(name)
                    } else {
                        Err(bad(
                            c,
                            format!("`{given}` isn't a category filters pick from; there are: {}", schedule::categories().join(", ")),
                        ))
                    }
                })
                .collect::<Result<_, _>>()?;
            f.categories.sort();
            f.categories.dedup();
        }
        Some(v) => return Err(bad(c, format!("`categories` is a list of categories, [\"walls\", \"doors\"…], not {v}"))),
        None => {}
    }
    match p.get("rules") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= schedule::MAX_FIELDS => {
            f.rules = a
                .iter()
                .map(|r| serde_json::from_value(r.clone()).map_err(|e| bad(c, format!("rule {r}: {e}"))))
                .collect::<Result<_, _>>()?;
        }
        Some(v) => return Err(bad(c, format!("`rules` is [{{field, op, value}}, …] (up to {}), not {v}", schedule::MAX_FIELDS))),
        None => {}
    }
    if was.as_ref() != Some(&f) {
        s.model_mut().view_filters.insert(name.clone(), f.clone());
        // Refused here, not only by the check after, so it names the command.
        f.check(&s.model).map_err(|e| bad(c, e))?;
    }
    Ok(json!({"name": name, "categories": f.categories, "rules": f.rules, "matches": f.matching(&s.model)}))
}

/// A name as a command takes it: text, trimmed, 1 to `MAX_TEXT` characters.
pub(super) fn name_of(c: &str, v: &Value, what: &str) -> Result<String, String> {
    match v.as_str().map(str::trim) {
        Some(n) if !n.is_empty() && n.chars().count() <= MAX_TEXT => Ok(n.to_string()),
        _ => Err(bad(c, format!("{what} is a name of 1 to {MAX_TEXT} characters, not {v}"))),
    }
}

/// `key` of `p` as an optional name: none when absent or null.
pub(super) fn name_opt(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => name_of(c, v, &format!("`{key}`")).map(Some),
        None => Ok(None),
    }
}

pub(super) fn view_phases(s: &mut Session, p: &Value) -> R {
    let c = "phase";
    let name = name_opt(c, p, "name")?;
    let (before, after) = (name_opt(c, p, "before")?, name_opt(c, p, "after")?);
    let rename = match p.get("rename") {
        None => None,
        Some(v) => Some(name_of(c, v, "`rename`")?),
    };
    let into = name_opt(c, p, "into")?;
    let delete = flag(c, p, "delete")?;
    let now = match p.get("now") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(n)) => Some(Some(n.clone())),
        Some(v) => return Err(bad(c, format!("`now` is a phase's name, or null, not {v}"))),
    };
    let known = |m: &Model, n: &str| -> Result<usize, String> {
        phasing::index(m, n).ok_or_else(|| bad(c, format!("no phase `{n}` (there are: {})", m.phases.join(", "))))
    };
    if let Some(name) = &name {
        let m = &s.model;
        let held = phasing::holds_phase(m, s.phase.as_deref(), name) || s.demolish.as_ref() == Some(name);
        if delete {
            known(m, name)?;
            if m.phases.len() == 1 {
                return Err(bad(c, format!("`{name}` is the project's only phase; a project has one at least")));
            }
            if let Some(to) = &into {
                if to == name {
                    return Err(bad(c, "`into` is another phase than the one that goes"));
                }
                known(m, to)?;
            } else if held {
                return Err(bad(c, format!("`{name}` is in use: say `into` which phase takes its elements and views")));
            }
            let m = s.model_mut();
            // What was made in the first phase holds no value: name it, so it goes where the others go.
            if m.phases.first() == Some(name) {
                phasing::pin_first(m);
            }
            m.phases.retain(|x| x != name);
            if let Some(to) = &into {
                phasing::move_phase(m, name, Some(to));
            }
            if s.phase.as_ref() == Some(name) {
                s.phase = into.clone();
            }
            if s.demolish.as_ref() == Some(name) {
                s.demolish = into;
            }
        } else if let Some(to) = &rename {
            known(m, name)?;
            if to != name && m.phases.contains(to) {
                return Err(bad(c, format!("there's a phase `{to}` already")));
            }
            let m = s.model_mut();
            if let Some(slot) = m.phases.iter_mut().find(|x| *x == name) {
                *slot = to.clone();
            }
            m.library.renamed(&LibKind::Phase, name, to);
            phasing::move_phase(m, name, Some(to));
            if s.phase.as_ref() == Some(name) {
                s.phase = Some(to.clone());
            }
            if s.demolish.as_ref() == Some(name) {
                s.demolish = Some(to.clone());
            }
        } else {
            if m.phases.contains(name) {
                return Err(bad(c, format!("there's a phase `{name}` already; rename or delete it")));
            }
            if before.is_some() && after.is_some() {
                return Err(bad(c, "`before` and `after` are two ways to say where; give one"));
            }
            let at = match (&before, &after) {
                (Some(b), _) => known(m, b)?,
                (_, Some(a)) => known(m, a)? + 1,
                _ => m.phases.len(),
            };
            let m = s.model_mut();
            // What holds no value was made in the first phase: a new first must not take it.
            if at == 0 {
                phasing::pin_first(m);
            }
            m.phases.insert(at, name.clone());
        }
    } else if rename.is_some() || delete || into.is_some() || before.is_some() || after.is_some() {
        return Err(bad(c, "`name` is required: the phase to rename, delete, or add"));
    }
    match p.get("overrides") {
        v if absent(v) => {}
        Some(Value::Object(o)) => {
            for (key, patch) in o {
                let status: phasing::Status = serde_json::from_value(json!(key))
                    .map_err(|_| bad(c, format!("`overrides`: `{key}` isn't a status: new, existing, demolished or temporary")))?;
                let now = s.model.phase_overrides.get(&status).cloned();
                let over = if patch.is_null() {
                    Override::default()
                } else {
                    merged_override(c, &format!("the {key} phase"), now.as_ref(), patch)?
                };
                let m = s.model_mut();
                if over.is_empty() {
                    m.phase_overrides.remove(&status);
                } else {
                    m.phase_overrides.insert(status, over);
                }
            }
        }
        Some(v) => return Err(bad(c, format!("`overrides` is {{status: override}}, not {v}"))),
        None => {}
    }
    if let Some(now) = now {
        if let Some(n) = &now {
            known(&s.model, n)?;
        }
        // A phase chosen is where things are made and stand: what a renovation status took down, no longer.
        (s.phase, s.demolish) = (now, None);
    }
    let m = &s.model;
    Ok(json!({"phases": m.phases, "now": s.phase, "overrides": m.phase_overrides}))
}

pub(super) fn renovation(s: &mut Session, p: &Value) -> R {
    let c = "renovation";
    let new = name_opt(c, p, "phase")?;
    let (existing, at) = phasing::renovation_phases(&s.model, new.as_deref()).map_err(|e| bad(c, e))?;
    let status = match p.get("status") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_str() {
            Some("new") => Some(Some(phasing::Status::New)),
            Some("existing") => Some(Some(phasing::Status::Existing)),
            Some("demolished") => Some(Some(phasing::Status::Demolished)),
            _ => return Err(bad(c, format!("`status` is existing, demolished or new, or null to follow the view, not {v}"))),
        },
    };
    let ids = if p.get("ids").is_some() || p.get("id").is_some() { Some(ids_param(c, &s.model, p)?) } else { None };
    let phase_name = |i: usize| s.model.phases.get(i).cloned();
    let (existing_name, new_name) = (phase_name(existing), phase_name(at));
    match (&ids, status) {
        (Some(_), Some(None)) => return Err(bad(c, "`status` is the one to give the elements: existing, demolished or new")),
        (Some(ids), Some(Some(status))) => {
            let m = s.model_mut();
            for id in ids {
                phasing::give_status(m, *id, status, at).map_err(|e| bad(c, e))?;
            }
        }
        (None, Some(status)) => {
            (s.phase, s.demolish) = match status {
                None => (None, None),
                Some(status) => phasing::drawn_in(&s.model, status, new.as_deref()).map_err(|e| bad(c, e))?,
            };
        }
        (_, None) => {}
    }
    let m = &s.model;
    let drawing = match (&s.phase, &s.demolish) {
        (None, None) => None,
        (made, down) => {
            let made = made.as_deref().map_or(Some(0), |n| phasing::index(m, n));
            let down = down.as_deref().and_then(|n| phasing::index(m, n));
            made.and_then(|made| phasing::status_at(made, down.filter(|d| *d >= made), at))
        }
    };
    let mut reply = json!({
        "status": drawing.map(phasing::Status::name), "now": s.phase, "demolish": s.demolish,
        "existing_phase": existing_name, "new_phase": new_name,
    });
    if let Some(ids) = ids {
        let of = |id: &Id| m.elements.get(*id).and_then(|e| phasing::status(m, e, at)).map(phasing::Status::name);
        let statuses: Vec<Option<&str>> = ids.iter().map(of).collect();
        let selection = match statuses.split_first() {
            Some((first, rest)) if rest.iter().all(|x| x == first) => json!(first),
            Some(_) => json!("mixed"),
            None => Value::Null,
        };
        reply["elements"] = ids.iter().zip(&statuses).map(|(id, st)| json!({"id": id, "status": st})).collect();
        reply["selection"] = selection;
    }
    Ok(reply)
}

#[cfg(test)]
mod max_file_tests {
    use super::*;

    #[test]
    fn an_ifc_file_may_be_twice_as_large_as_a_project_so_issue_264s_opens() {
        // Issue #264: an IFC file of 282,607,463 bytes was refused as too large; a project or a family keeps its 256 MiB.
        assert!(max_file("ifc") > 282_607_463);
        assert_eq!(max_file("ifc"), 512 << 20);
        for other in ["bimcraft", "json", "", "ifczip", "IFC"] {
            assert_eq!(max_file(other), MAX_FILE, "{other}");
        }
    }
}
