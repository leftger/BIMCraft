#[allow(unused_imports)]
use super::*;

/// A PDF's page read: its drawing, and its size on paper, mm.
pub(super) type PdfRead = (crate::pdf_in::PdfDoc, [f64; 2]);

/// The picture of the PNG or JPEG file at `path`, as the project would hold it; of a PDF, a picture of its page `page` (the
/// first unless given), and the page read as a drawing.
pub(super) fn read_picture(
    c: &str,
    s: &Session,
    path: &str,
    page: Option<u32>,
) -> Result<(crate::texture::Picture, Option<PdfRead>), String> {
    let full = beside(s, path);
    let pdf = ext(&full) == "pdf";
    let most = if pdf { crate::pdf_in::MAX_BYTES } else { texture::MAX_BYTES as u64 };
    let size = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if size > most {
        return Err(bad(c, format!("{} is {size} bytes; a file to place is up to {most}", full.display())));
    }
    if page.is_some() && !pdf {
        return Err(bad(c, "`page` is a PDF's: give a .pdf, or no `page`"));
    }
    let bytes = std::fs::read(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let name = full.file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    let at = |e: String| bad(c, format!("{}: {e}", full.display()));
    if pdf {
        let n = usize::try_from(page.unwrap_or(1)).unwrap_or(usize::MAX);
        let (picture, mm, _) = crate::pdf_in::page(&name, bytes.clone(), n).map_err(at)?;
        let doc = crate::pdf_in::PdfDoc::new(&name, bytes, page.unwrap_or(1)).map_err(at)?;
        return Ok((picture, Some((doc, mm))));
    }
    Ok((Picture::import_at(&name, &bytes, texture::MAX_PLACED_SIDE).map_err(at)?, None))
}

/// `page`, a PDF's page from 1, if given.
pub(super) fn page_param(c: &str, p: &Value) -> Result<Option<u32>, String> {
    match p.get("page") {
        v if absent(v) => Ok(None),
        Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n >= 1) {
            Some(n) => Ok(Some(n)),
            None => Err(bad(c, format!("`page` is a PDF's page, from 1, not {v}"))),
        },
        None => Ok(None),
    }
}

pub(super) fn image(s: &mut Session, p: &Value) -> R {
    let c = "image";
    let m = &s.model;
    let (level, view) = if absent(p.get("view")) {
        (level_param(c, m, p, "level")?, None)
    } else {
        let (level, plan) = plan_param(c, m, p, "view")?;
        if !absent(p.get("level")) && level_param(c, m, p, "level")? != level {
            return Err(bad(c, "`view` is a plan of another level than `level`; give the one, or a plan of the other"));
        }
        (level, Some(plan.unwrap_or(level)))
    };
    let link = flag(c, p, "link")?;
    let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let page = page_param(c, p)?;
    let (picture, path, paper) = match (string(c, p, "path")?, string(c, p, "picture")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path`, a PNG or JPEG file, or `picture`, one the project holds; not both")),
        (None, None) => return Err(bad(c, "give `path`, a PNG or JPEG file, or `picture`, the id of one the project holds")),
        (None, Some(id)) => {
            if link {
                return Err(bad(c, "`link` keeps the file a picture comes from: give `path`"));
            }
            let held = m.images.get(&id).cloned().ok_or_else(|| bad(c, format!("the project holds no picture `{id}`")))?;
            (held, None, None)
        }
        (Some(path), None) => {
            let (picture, pdf) = read_picture(c, s, &path, page)?;
            (picture, link.then_some(path), pdf)
        }
    };
    let (pdf, paper) = match paper {
        Some((doc, mm)) => (Some(doc), Some(mm)),
        None => (None, None),
    };
    let (w, h) = picture.size();
    // A PDF's page at its paper's size at the plan's scale, so a drawing made at that scale lies true; a picture, 10 mm a pixel.
    let width = match (num(c, p, "width")?, paper) {
        (Some(w), _) => w,
        (None, Some([mm, _])) => mm * crate::graphics::scale_of(&s.model, view.unwrap_or(level)),
        (None, None) => w as f64 * 10.0,
    };
    let page = paper.map(|_| page.unwrap_or(1));
    let id = picture.id();
    let front = flag(c, p, "front")?;
    let snaps = flag(c, p, "snaps")?;
    let m = s.model_mut();
    m.images.entry(id.clone()).or_insert(picture);
    if let Some(doc) = pdf {
        m.pdfs.entry(id.clone()).or_insert(doc);
    }
    let placed =
        crate::model::PlacedImage { picture: id.clone(), level, at, width, view, path, page, front, flip_x: false, flip_y: false, snaps };
    let height = placed.height(m);
    let missing = m.pdfs.get(&id).map(|d| d.missing_fonts().to_vec()).unwrap_or_default();
    let new = m.insert(Element::Image(placed));
    let mut out = json!({"id": new, "picture": id, "size": [w, h], "width": width, "height": height});
    if !missing.is_empty() {
        out["missing_fonts"] = json!(missing);
    }
    Ok(out)
}

pub(super) fn pdf_pages(s: &mut Session, p: &Value) -> R {
    let c = "pdf_pages";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, a PDF, is required"))?;
    let full = beside(s, &path);
    let size = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if size > crate::pdf_in::MAX_BYTES {
        return Err(bad(c, format!("{} is {size} bytes; a PDF is read up to {}", full.display(), crate::pdf_in::MAX_BYTES)));
    }
    let bytes = std::fs::read(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let pages = crate::pdf_in::pages(bytes).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let rows: Vec<Value> = pages.iter().enumerate().map(|(i, [w, h])| json!({"page": i + 1, "size": [w.round(), h.round()]})).collect();
    Ok(json!({"pages": rows}))
}

pub(super) fn reload_image(s: &mut Session, p: &Value) -> R {
    let c = "reload_image";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, an image, is required"))?;
    let Some(Element::Image(im)) = s.model.elements.get(id) else { return Err(bad(c, format!("element {id} is not an image"))) };
    let (old, was, was_page) = (im.picture.clone(), im.path.clone(), im.page);
    let path = match (string(c, p, "path")?, &was) {
        (Some(path), _) => path,
        (None, Some(path)) => path.clone(),
        (None, None) => return Err(bad(c, format!("image {id} isn't linked; give `path`, a file to reload it from"))),
    };
    // A PDF's page: the one asked for, else the one it was.
    let pdf = ext(Path::new(&path)) == "pdf";
    let page = if pdf { page_param(c, p)?.or(was_page).or(Some(1)) } else { page_param(c, p)? };
    let (picture, pdf) = read_picture(c, s, &path, page)?;
    let new = picture.id();
    let m = s.model_mut();
    m.images.entry(new.clone()).or_insert(picture);
    if let Some((doc, _)) = pdf {
        m.pdfs.insert(new.clone(), doc);
    }
    // Every image of the same picture and file reads it: Revit reloads a linked image's type, its instances with it.
    let of_it: Vec<Id> =
        m.elements.iter().filter(|(_, e)| matches!(e, Element::Image(x) if x.picture == old && x.path == was)).map(|(id, _)| *id).collect();
    for i in &of_it {
        if let Some(Element::Image(x)) = m.elements.get_mut(*i) {
            x.picture.clone_from(&new);
            x.path = Some(path.clone());
            x.page = page;
        }
    }
    // The picture it showed, if nothing else shows it now.
    if old != new && !m.library_uses().contains_key(&(LibKind::Picture, old.clone())) {
        m.images.remove(&old);
        m.pdfs.remove(&old);
    }
    let mut out = json!({"picture": new, "images": of_it});
    if let Some(missing) = m.pdfs.get(&new).map(|d| d.missing_fonts()).filter(|f| !f.is_empty()) {
        out["missing_fonts"] = json!(missing);
    }
    Ok(out)
}

pub(super) fn import_cad(s: &mut Session, p: &Value) -> R {
    let c = "import_cad";
    let m = &s.model;
    let (level, view) = if absent(p.get("view")) {
        (level_param(c, m, p, "level")?, None)
    } else {
        let (level, plan) = plan_param(c, m, p, "view")?;
        if !absent(p.get("level")) && level_param(c, m, p, "level")? != level {
            return Err(bad(c, "`view` is a plan of another level than `level`; give the one, or a plan of the other"));
        }
        (level, Some(plan.unwrap_or(level)))
    };
    let link = flag(c, p, "link")?;
    let mut notes = Vec::new();
    let (name, cad, new) = match (string(c, p, "path")?, string(c, p, "cad")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path`, a DXF file to bring in, or `cad`, a drawing the project holds; not both")),
        (None, None) => return Err(bad(c, "give `path`, a DXF file to bring in, or `cad`, the name of a drawing the project holds")),
        (None, Some(n)) => {
            let cad = m.cads.get(&n).cloned().ok_or_else(|| {
                let names: Vec<&str> = m.cads.keys().map(String::as_str).collect();
                let held = if names.is_empty() { "none".into() } else { names.join(", ") };
                bad(c, format!("the project holds no CAD drawing named `{n}` (it holds: {held})"))
            })?;
            (n, cad, false)
        }
        (Some(path), None) => {
            let source = Path::new(&path).file_name().map_or_else(|| path.clone(), |f| f.to_string_lossy().into_owned());
            let stem =
                Path::new(&path).file_stem().map_or_else(|| "Drawing".into(), |f| f.to_string_lossy().chars().take(MAX_TEXT).collect());
            let name = string(c, p, "name")?.unwrap_or(stem);
            if name.trim().is_empty() {
                return Err(bad(c, "a CAD drawing needs a `name`"));
            }
            if m.cads.contains_key(&name) {
                return Err(bad(
                    c,
                    format!(
                        "the project already holds a CAD drawing named `{name}`: place it again with `cad`, or bring this file in under another `name`"
                    ),
                ));
            }
            if m.cads.len() >= crate::cad::MAX_CADS {
                return Err(bad(
                    c,
                    format!("the project holds {} CAD drawings already; delete the imports of one first", crate::cad::MAX_CADS),
                ));
            }
            let (bytes, read_notes) = read_dxf_file(s, &path).map_err(|e| bad(c, e))?;
            notes = read_notes;
            let held: usize = m.cads.values().map(Cad::len).sum();
            if held + bytes.len() > crate::cad::MAX_HELD {
                return Err(bad(
                    c,
                    format!("the project's CAD drawings would hold {} bytes; it holds up to {}", held + bytes.len(), crate::cad::MAX_HELD),
                ));
            }
            let cad = Cad::new(&source, link.then_some(path.clone()), bytes).map_err(|e| bad(c, format!("{path}: {e}")))?;
            (name, cad, true)
        }
    };
    if link && !new {
        return Err(bad(c, "`link` is for a file brought in by `path`; a drawing the project holds stays as it's held"));
    }
    let dxf = cad.dxf();
    let scale = match (string(c, p, "units")?.as_deref(), num(c, p, "scale")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `units` or `scale`, not both")),
        (_, Some(k)) if crate::model::CAD_SCALE.contains(&k) => k,
        (_, Some(k)) => {
            let (lo, hi) = (crate::model::CAD_SCALE.start(), crate::model::CAD_SCALE.end());
            return Err(bad(c, format!("`scale` is mm to each of the drawing's units, from {lo} to {hi}, not {k}")));
        }
        (None | Some("auto"), None) => {
            let bulk = cad.bulk().unwrap_or_default();
            let (k, note) = auto_scale(&s.model, dxf.scale, &dxf.unit, (bulk[0] + bulk[1]) * 0.5);
            notes.extend(note);
            k
        }
        (Some(u), None) => cloud::unit(u).ok_or_else(|| bad(c, format!("`units` is auto, mm, cm, m, in or ft, not {u}")))?,
    };
    let unit_warning = (absent(p.get("units")) || string(c, p, "units")?.as_deref() == Some("auto"))
        && absent(p.get("scale"))
        && s.model.site().map().is_none()
        && looks_like_map(dxf.scale, (cad.bulk().unwrap_or_default()[0] + cad.bulk().unwrap_or_default()[1]) * 0.5) == Some(false);
    let file_unit = dxf.unit.clone();
    let bulk = cad.bulk().unwrap_or_default();
    let middle = (bulk[0] + bulk[1]) * 0.5;
    let acquire = flag(c, p, "acquire")?;
    let mut site = s.model.site().clone();
    let mut acquired = None;
    let (origin, at, angle, scale) = match string(c, p, "position")?.as_deref() {
        None | Some("center" | "centre") => {
            (middle, point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0)), num(c, p, "angle")?.unwrap_or(0.0), scale)
        }
        Some("origin") => {
            // Its origin on `at`: refused where that puts the drawing past what a model reaches, saying how to bring it in.
            let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
            let here = [at.0 + middle.0 * scale, at.1 + middle.1 * scale, 0.0];
            if !(here[0].abs() <= MAX_COORD && here[1].abs() <= MAX_COORD) {
                return Err(bad(
                    c,
                    format!(
                        "{}; or place it by shared coordinates (`position`: shared), or by its middle (`position`: center) and then take the project's coordinates from it \
                         (`coordinates` with `acquire`)",
                        far_message(here)
                    ),
                ));
            }
            (P2(0.0, 0.0), at, num(c, p, "angle")?.unwrap_or(0.0), scale)
        }
        Some("shared") => {
            // Its file's coordinates are the map's: its middle goes where the active location puts it, turned and scaled to match.
            let q = [middle.0 * scale, middle.1 * scale, 0.0];
            if acquire {
                site.acquire(q);
                site.check().map_err(|e| bad(c, e))?;
                acquired = Some(site.location(s.model.coordinates.survey));
            }
            let here = site.to_internal(q);
            if !(here[0].abs() <= MAX_COORD && here[1].abs() <= MAX_COORD) {
                return Err(bad(c, far_message(here)));
            }
            (middle, P2(here[0], here[1]), -site.rotation, scale / site.scale)
        }
        Some(o) => {
            return Err(bad(
                c,
                format!(
                    "`position` is center (the middle of the drawing on `at`), origin (its origin on `at`) or shared (where its \
                     coordinates, the map's, put it by the active location), not {o}"
                ),
            ));
        }
    };
    let hidden: BTreeSet<String> = match p.get("layers") {
        None | Some(Value::Null) => off_layers(&cad),
        Some(Value::String(w)) if w == "visible" => off_layers(&cad),
        Some(Value::String(w)) if w == "all" => BTreeSet::new(),
        Some(Value::Array(_)) => {
            let keep: BTreeSet<String> = layer_list(c, p, "layers", &cad)?.into_iter().collect();
            dxf.layers.iter().filter(|l| !keep.contains(&l.name)).map(|l| l.name.clone()).collect()
        }
        Some(v) => {
            return Err(bad(
                c,
                format!("`layers` is visible (those the file has on and thawed), all, or a list of the layers to show, not {v}"),
            ));
        }
    };
    let colors = match string(c, p, "colors")? {
        None => Colors::Preserve,
        Some(n) => Colors::from_name(&n).ok_or_else(|| bad(c, format!("`colors` is preserve, invert or black, not {n}")))?,
    };
    // The unit it was read in: the one given, else its file's.
    let unit = match string(c, p, "units")?.filter(|u| u != "auto") {
        Some(u) => format!("{u} (its file says {})", dxf.unit),
        None if p.get("scale").is_some_and(|v| !v.is_null()) => format!("a scale of its own (its file says {})", dxf.unit),
        None if dxf.scale.is_some_and(|k| (k - scale).abs() > 1e-9) => format!("the map system's (its file says {})", dxf.unit),
        None if dxf.scale.is_some() => dxf.unit.clone(),
        None => format!("{} (read as mm unless `units` says)", dxf.unit),
    };
    if dxf.paper {
        notes.push("its model space draws nothing, so its paper space (the sheet laid out there) came in, in paper units".to_string());
    }
    let (entities, layers, far, left_out) = (dxf.entities.len(), dxf.layers.len(), cad.far(), dxf.left_out.clone());
    let elevations = crate::cad::elevations(&cad, scale);
    let source = cad.source().to_string();
    let m = s.model_mut();
    if new {
        m.cads.insert(name.clone(), cad);
    }
    if acquired.is_some() {
        m.set_site(site);
    }
    let id = m.insert(Element::CadImport(CadImport { cad: name.clone(), level, at, origin, scale, angle, view, hidden, colors }));
    let extents = m.cad_box(id);
    let mut reply = json!({
        "id": id, "cad": name, "source": source, "unit": unit, "scale": scale, "entities": entities, "layers": layers,
        "extents": extents, "far": far, "left_out": left_out, "elevations": elevations,
    });
    if !notes.is_empty() {
        reply["notes"] = json!(notes);
    }
    if let Some(l) = acquired {
        reply["acquired"] = json!(l);
    }
    if unit_warning {
        reply["warning"] = json!(format!(
            "its file says its units are {}, and its coordinates look like map coordinates: if they are in metres, bring it in \
             again with units m (Import units: m), or set the project's map system first and it is read in its unit",
            spelled(&file_unit)
        ));
    }
    if far > 0 {
        reply["warning"] = json!(format!(
            "{far} of its entities lie far from the rest of the drawing: they're drawn where they are, and left out of its extents. \
             Delete them in the program that made the drawing, or hide their layers"
        ));
    }
    Ok(reply)
}

/// An import's layers, and which it shows: in every view, or in one (its Visibility/Graphics' Imported Categories).
pub(super) fn cad_layers(s: &mut Session, p: &Value) -> R {
    let c = "cad_layers";
    let m = &s.model;
    let (id, ci) = cad_import(c, m, p)?;
    let cad = m.cads.get(&ci.cad).ok_or_else(|| bad(c, format!("the project holds no CAD drawing named `{}`", ci.cad)))?.clone();
    let (hide, show) = (layer_list(c, p, "hide", &cad)?, layer_list(c, p, "show", &cad)?);
    if let Some(both) = hide.iter().find(|h| show.contains(h)) {
        return Err(bad(c, format!("layer `{both}` is in `hide` and in `show`; give it in one")));
    }
    let name = ci.cad.clone();
    let mut hidden = ci.hidden.clone();
    let view = if absent(p.get("view")) { None } else { Some(view_param(c, m, p, false)?) };
    let in_view = match view {
        None => {
            hidden.extend(hide);
            for l in &show {
                hidden.remove(l);
            }
            if hidden != ci.hidden
                && let Some(Element::CadImport(ci)) = s.model_mut().elements.get_mut(id)
            {
                ci.hidden = hidden.clone();
            }
            None
        }
        Some(v) => {
            let mut g = graphics::graphics_of(m, v)
                .cloned()
                .ok_or_else(|| bad(c, format!("{} isn't a plan, a section, an elevation or a 3D view", view_title(m, v))))?;
            let was = g.layers.get(&name).cloned().unwrap_or_default();
            let mut now = was.clone();
            now.extend(hide);
            for l in &show {
                now.remove(l);
            }
            if now != was {
                not_dependent(c, m, v, "graphics")?;
                if now.is_empty() {
                    g.layers.remove(&name);
                } else {
                    g.layers.insert(name.clone(), now.clone());
                }
                g.check(m).map_err(|e| bad(c, e))?;
                set_graphics(s.model_mut(), v, g);
            }
            Some(now)
        }
    };
    Ok(json!({"id": id, "cad": name, "layers": layers_json(&cad, &hidden, in_view.as_ref())}))
}

/// A linked drawing read again from its file.
pub(super) fn reload_cad(s: &mut Session, p: &Value) -> R {
    let c = "reload_cad";
    let name = string(c, p, "cad")?.ok_or_else(|| bad(c, "`cad`, the name of a linked CAD drawing, is required"))?;
    let cad = s.model.cads.get(&name).cloned().ok_or_else(|| bad(c, format!("the project holds no CAD drawing named `{name}`")))?;
    // Reload From: another file, which the drawing is linked to from then on.
    let path = match string(c, p, "path")? {
        Some(path) => path,
        None => cad
            .path()
            .map(str::to_string)
            .ok_or_else(|| bad(c, format!("CAD drawing `{name}` isn't linked; give `path`, a file to reload it from")))?,
    };
    let (bytes, _) = read_dxf_file(s, &path).map_err(|e| bad(c, e))?;
    if cad.same_bytes(&bytes) {
        if cad.path() != Some(path.as_str()) {
            s.model_mut().cads.insert(name.clone(), cad.linked(Some(path)));
        }
        return Ok(json!({"cad": name, "changed": false}));
    }
    let new = Cad::new(cad.source(), Some(path.clone()), bytes).map_err(|e| bad(c, format!("{path}: {e}")))?;
    let entities = new.dxf().entities.len();
    s.model_mut().cads.insert(name.clone(), new);
    Ok(json!({"cad": name, "changed": true, "entities": entities}))
}

/// Every linked drawing read again, as opening a project does; those that couldn't be, as `{cad, error}`. A drawing whose file
/// is gone keeps what the project holds of it.
pub(super) fn relink_cads(s: &mut Session) -> Vec<Value> {
    let linked: Vec<(String, String)> = s.model.cads.iter().filter_map(|(n, cad)| Some((n.clone(), cad.path()?.to_string()))).collect();
    let mut failed = Vec::new();
    for (name, path) in linked {
        let read = read_dxf_file(s, &path).and_then(|(bytes, _)| {
            let held = s.model.cads.get(&name);
            if held.is_some_and(|h| h.same_bytes(&bytes)) {
                return Ok(None);
            }
            let source = held.map_or(name.as_str(), |h| h.source());
            Cad::new(source, Some(path.clone()), bytes).map(Some)
        });
        match read {
            Ok(Some(cad)) => {
                Arc::make_mut(&mut s.model).cads.insert(name, cad);
            }
            Ok(None) => {}
            Err(error) => failed.push(json!({"cad": name, "error": error})),
        }
    }
    failed
}

/// What of an import lies nearest a point: Revit's Query.
pub(super) fn cad_query(s: &mut Session, p: &Value) -> R {
    let c = "cad_query";
    let m = &s.model;
    let (id, ci) = cad_import(c, m, p)?;
    let at = point_req(c, p, "at")?;
    let reach = num(c, p, "reach")?.unwrap_or(100.0);
    if reach <= 0.0 {
        return Err(bad(c, format!("`reach` is how far from `at` to look, mm, above 0, not {reach}")));
    }
    let cad = m.cads.get(&ci.cad).ok_or_else(|| bad(c, format!("the project holds no CAD drawing named `{}`", ci.cad)))?;
    let Some((e, d)) = crate::cad::nearest(cad, ci, at, reach) else { return Ok(json!({"id": id, "found": false})) };
    let color = cad.color(e, Colors::Preserve).map(|c| json!([c.0, c.1, c.2]));
    let linetype = e.linetype.clone().or_else(|| cad.dxf().layer(&e.layer).map(|l| l.linetype.clone()));
    let mut reply = json!({
        "id": id, "found": true, "kind": crate::cad::kind(&e.shape), "layer": e.layer, "color": color,
        "linetype": linetype, "weight": e.weight, "distance": hundredth(d),
    });
    match &e.z {
        Some(crate::dxf::Z::Flat(z)) => reply["z"] = json!(hundredth(z * ci.scale)),
        Some(crate::dxf::Z::Each(each)) => reply["z"] = json!(each.iter().map(|z| hundredth(z * ci.scale)).collect::<Vec<_>>()),
        None => {}
    }
    Ok(reply)
}

pub(super) fn grid(s: &mut Session, p: &Value) -> R {
    let c = "grid";
    let (start, end) = (point_req(c, p, "start")?, point_req(c, p, "end")?);
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => next_grid_name(&s.model),
    };
    let type_name = match name_param(c, p, "type")? {
        Some(t) => {
            if !s.model.grid_types.contains_key(&t) {
                let there: Vec<&str> = s.model.grid_types.keys().map(String::as_str).collect();
                return Err(bad(c, format!("there's no grid type `{t}` (there are: {})", there.join(", "))));
            }
            t
        }
        None => s.model.default_type("grid").map(String::from).unwrap_or_default(),
    };
    let id = s.model_mut().insert(Element::Grid(Grid { name: name.clone(), type_name, start, end }));
    Ok(json!({"id": id, "name": name}))
}

pub(super) fn property_line(s: &mut Session, p: &Value) -> R {
    let c = "property_line";
    only(c, p, &["points", "sketch", "name", "level"])?;
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    // Sketched (the desktop's Property Line tool), the boundary is its lines solved; a property is one ring.
    let mut pts = match sketched(c, p, "", &[])? {
        Some(_) if !absent(p.get("points")) => return Err(bad(c, "give the boundary as `sketch` or `points`, not both")),
        Some((r, _)) if r.holes.is_empty() => r.outer,
        Some(_) => return Err(bad(c, "the sketch has a loop inside its outline; a property line is one ring: draw it without")),
        None => points(c, p, "points")?,
    };
    if pts.len() > 3 && pts.first() == pts.last() {
        pts.pop();
    }
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(bimcraft_i18n::msg!("Property Line"));
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::PropertyLine(pl) => Some(pl.name.as_str()),
                    _ => None,
                })
                .collect();
            (1..).map(|k| format!("{word} {k}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let area = m2(geom::area(&pts).abs());
    let id = s.model_mut().insert(Element::PropertyLine(PropertyLine { name: name.clone(), level, points: pts }));
    Ok(json!({"id": id, "name": name, "area_m2": area}))
}

pub(super) fn toposolid(s: &mut Session, p: &Value) -> R {
    let c = "toposolid";
    only(c, p, &["type", "boundary", "sketch", "points", "level", "offset", "interval", "name"])?;
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "toposolid")?;
    // Drawn in the Sketch Editor, the outline is its lines solved; a toposolid is one ring, with no holes.
    let mut boundary = match sketched(c, p, "", &[])? {
        Some((r, _)) if r.holes.is_empty() => r.outer,
        Some(_) => return Err(bad(c, "the sketch has a loop inside its outline; a toposolid is one ring: draw it without")),
        None => ring(points(c, p, "boundary")?),
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let offset = num(c, p, "offset")?.unwrap_or(0.0);
    let interval = num(c, p, "interval")?.unwrap_or(1000.0);
    let base = m.elevation(level) + offset;
    // Survey points, their z in project coordinates: kept above the flat top, as a floor's shape points are.
    let survey = if absent(p.get("points")) { Vec::new() } else { points3(c, p, "points")? };
    let points: Vec<crate::model::ShapePoint> =
        survey.into_iter().map(|[x, y, z]| crate::model::ShapePoint { at: P2(x, y), z: z - base, ..Default::default() }).collect();
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(bimcraft_i18n::msg!("Toposolid"));
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::Toposolid(t) => Some(t.name.as_str()),
                    _ => None,
                })
                .collect();
            (1..).map(|k| format!("{word} {k}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let area = m2(geom::area(&boundary).abs());
    let solid = Toposolid {
        type_name,
        level,
        boundary,
        offset,
        shape: crate::model::Shape { points, lines: Vec::new() },
        interval,
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
        name: name.clone(),
        params: BTreeMap::new(),
    };
    let id = s.model_mut().insert(Element::Toposolid(solid));
    let Some(Element::Toposolid(t)) = s.model.elements.get(id) else {
        return Err(bad(c, "the toposolid went missing as it was made"));
    };
    let (lo, hi) = s.model.toposolid_range(t);
    let volume = (s.model.toposolid_volume(t) / 1e6).round() / 1e3;
    let thickness = s.model.toposolid_thickness(t);
    Ok(json!({
        "id": id,
        "name": name,
        "area_m2": area,
        "volume_m3": volume,
        "thickness": thickness,
        "top": [hundredth(lo), hundredth(hi)],
        "bottom": [hundredth(lo - thickness), hundredth(hi - thickness)],
    }))
}

pub(super) fn contours(s: &mut Session, p: &Value) -> R {
    let c = "contours";
    only(c, p, &["id"])?;
    let key = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the toposolid, is required"))?;
    let id = s.model.elements.id(key).ok_or_else(|| bad(c, format!("no element {key}")))?;
    let Some(Element::Toposolid(t)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{id} is not a toposolid")));
    };
    let levels: Vec<Value> = s
        .model
        .toposolid_contours(t)
        .into_iter()
        .map(|(z, lines)| json!({"z": hundredth(z), "lines": lines.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>()}))
        .collect();
    Ok(json!({"id": id, "interval": t.interval, "levels": levels}))
}

pub(super) fn room_separator(s: &mut Session, p: &Value) -> R {
    let c = "room_separator";
    let mut pts = points(c, p, "points")?;
    if pts.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let level = level_param(c, &s.model, p, "level")?;
    let m = s.model_mut();
    let ids: Vec<Id> = pts
        .windows(2)
        .filter_map(|seg| match seg {
            [a, b] => Some(m.insert(Element::RoomSeparator(RoomSeparator { level, start: *a, end: *b }))),
            _ => None,
        })
        .collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn rebar_bars(s: &mut Session, p: &Value) -> R {
    let c = "rebar";
    let mut path = points3(c, p, "points")?;
    if path.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = path.first()
    {
        path.push(first);
    }
    if rebar::length(&path) <= TOL {
        return Err(bad(c, "the bar is too short: its points are all in one place"));
    }
    let diameter = num(c, p, "diameter")?.ok_or_else(|| bad(c, "`diameter` in mm is required"))?;
    let (thin, thick) = rebar::DIAMETERS;
    if !(thin..=thick).contains(&diameter) {
        return Err(bad(c, format!("`diameter` {diameter} mm isn't between {thin} and {thick} mm")));
    }
    let grade = string(c, p, "grade")?.unwrap_or_else(|| rebar::GRADE.into());
    if grade.trim().is_empty() {
        return Err(bad(c, "`grade` can't be blank"));
    }
    let layer = string(c, p, "layer")?.unwrap_or_default();
    let count = count_opt(c, p, "count", 1)?;
    if !(1..=rebar::MAX_BARS).contains(&count) || count.saturating_mul(path.len()) > MAX_POINTS {
        return Err(bad(c, format!("`count` is 1 to {} bars, and the bars' points together up to {MAX_POINTS}", rebar::MAX_BARS)));
    }
    let step = match p.get("step") {
        Some(v) if !v.is_null() => point3(v).ok_or_else(|| bad(c, format!("`step` must be [dx, dy, dz] in mm, got {v}")))?,
        _ if count > 1 => return Err(bad(c, "`step` [dx, dy, dz] is required for more than one bar")),
        _ => [0.0; 3],
    };
    let m = &s.model;
    let host = match id_opt(c, p, "host")? {
        Some(h) => Some(m.elements.id(h).ok_or_else(|| bad(c, format!("no element {h}")))?),
        None => None,
    };
    // Its host's level, unless told another.
    let hosted_at = host.and_then(|h| m.elements.get(h)).and_then(|e| m.level_of(e));
    let level = match hosted_at {
        Some(l) if absent(p.get("level")) => l,
        _ => level_param(c, m, p, "level")?,
    };
    let host = host.map(|h| m.guid(h));
    let m = s.model_mut();
    let ids: Vec<Id> = (0..count)
        .map(|k| {
            let k = k as f64;
            let path = path.iter().map(|q| [q[0] + k * step[0], q[1] + k * step[1], q[2] + k * step[2]]).collect();
            m.insert(Element::Rebar(Rebar { level, host, path, diameter, grade: grade.clone(), layer: layer.clone() }))
        })
        .collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn reinforce_host(s: &mut Session, p: &Value) -> R {
    let c = "reinforce";
    let m = &s.model;
    // A preset's parameters, which what is given with it replaces.
    let preset = string(c, p, "preset")?;
    let merged;
    let (p, kind) = match &preset {
        None => (p, None),
        Some(name) => {
            let pre = m.reinforcement.get(name).ok_or_else(|| bad(c, format!("there's no reinforcement preset `{name}`")))?;
            let mut all = pre.params.clone();
            all.extend(p.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != "preset").map(|(k, v)| (k.clone(), v.clone())));
            merged = Value::Object(all);
            (&merged, Some((name, pre.kind.as_str())))
        }
    };
    // One `host`, or a list of `hosts`, each armed alike; each once.
    let hosts: Vec<Id> = match (p.get("host"), p.get("hosts")) {
        (Some(h), Some(l)) if !absent(Some(h)) && !absent(Some(l)) => return Err(bad(c, "give `host` or `hosts`, not both")),
        (v, Some(Value::Array(a))) if absent(v) && (1..=rebar::MAX_HOSTS).contains(&a.len()) => {
            let mut seen = BTreeSet::new();
            a.iter().map(|v| element_id(c, m, v)).collect::<Result<Vec<Id>, String>>()?.into_iter().filter(|id| seen.insert(*id)).collect()
        }
        (v, Some(l)) if absent(v) && !absent(Some(l)) => {
            return Err(bad(c, format!("`hosts` is a list of 1 to {} elements", rebar::MAX_HOSTS)));
        }
        _ => {
            let host = id_opt(c, p, "host")?.ok_or_else(|| bad(c, "`host` (an element) or `hosts` (a list of them) is required"))?;
            vec![m.elements.id(host).ok_or_else(|| bad(c, format!("no element {host}")))?]
        }
    };
    let several = hosts.len() > 1;
    let mut made = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut total = 0;
    for id in &hosts {
        let element = m.elements.get(*id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        let level = m.level_of(element).ok_or_else(|| bad(c, "that element has no level"))?;
        if let Some((name, kind)) = kind.filter(|(_, k)| crate::reinforce::kind_of(element) != Some(*k)) {
            return Err(bad(c, format!("preset `{name}` is for a {kind}, and {id} is a {}", element.category())));
        }
        let crate::reinforce::Made { bars, notes: its } = crate::reinforce::bars(m, element, p)
            .map_err(|e| if several { format!("{e} (for the {} {id})", element.category()) } else { e })?;
        notes.extend(its.into_iter().map(|n| if several { format!("{n} (for the {} {id})", element.category()) } else { n }));
        total += bars.len();
        if total > rebar::MAX_BARS_ALL {
            return Err(bad(
                c,
                format!(
                    "that is more than the {} bars a command makes: arm fewer elements at once, or widen a spacing",
                    rebar::MAX_BARS_ALL
                ),
            ));
        }
        made.push((*id, m.guid(*id), level, bars));
    }
    let hosted: BTreeSet<Guid> = made.iter().map(|(_, g, _, _)| *g).collect();
    // The bars each made before, which this replaces; a bar with no layer was drawn by hand.
    let old: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Rebar(r) if r.host.is_some_and(|h| hosted.contains(&h)) && !r.layer.is_empty()))
        .map(|(i, _)| *i)
        .collect();
    let weight: f64 = made.iter().flat_map(|(_, _, _, bars)| bars).map(|b| rebar::weight_kg(b.diameter, rebar::length(&b.path))).sum();
    let m = s.model_mut();
    for i in &old {
        // A pinned bar the rule made goes as the others do, and its pin with it: the bars in its place are new elements.
        let g = m.guid(*i);
        m.pinned.remove(&g);
        m.elements.remove(*i);
    }
    let mut ids: Vec<Id> = Vec::new();
    for (_, guid, level, bars) in made {
        for b in bars {
            ids.push(m.insert(Element::Rebar(Rebar {
                level,
                host: Some(guid),
                path: b.path,
                diameter: b.diameter,
                grade: b.grade,
                layer: b.layer.into(),
            })));
        }
    }
    notes.truncate(rebar::MAX_NOTES);
    Ok(
        json!({"ids": ids, "count": ids.len(), "hosts": hosts.len(), "removed": old.len(), "weight_kg": (weight * 1000.0).round() / 1000.0, "notes": notes}),
    )
}

pub(super) fn reinforcement_preset(s: &mut Session, p: &Value) -> R {
    let c = "reinforcement_preset";
    only(c, p, &["name", "kind", "params", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"presets": s.model.reinforcement}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.reinforcement.remove(&name).is_none() {
            return Err(bad(c, format!("there's no reinforcement preset `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let was = m.reinforcement.get(&name).cloned();
    let kind = string(c, p, "kind")?
        .or_else(|| was.as_ref().map(|w| w.kind.clone()))
        .ok_or_else(|| bad(c, format!("`kind` ({}) is required for a new preset", crate::reinforce::KINDS.join(", "))))?;
    let params = match p.get("params") {
        Some(Value::Object(o)) => o.clone(),
        None | Some(Value::Null) => was.map(|w| w.params).ok_or_else(|| bad(c, "`params` {…} is required for a new preset"))?,
        Some(v) => return Err(bad(c, format!("`params` must be an object of reinforce's parameters, got {v}"))),
    };
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.reinforcement.contains_key(&to) {
                return Err(bad(c, format!("there's already a reinforcement preset `{to}`")));
            }
            m.reinforcement.remove(&name);
            rename_entry(m, &LibKind::ReinforcementPreset, &name, &to);
            to
        }
        _ => name,
    };
    let preset = crate::reinforce::Preset { kind, params };
    preset.check(&name).map_err(|e| bad(c, e))?;
    if !m.reinforcement.contains_key(&name) && m.reinforcement.len() >= crate::reinforce::MAX_PRESETS {
        return Err(bad(c, format!("the project holds up to {} presets", crate::reinforce::MAX_PRESETS)));
    }
    m.reinforcement.insert(name.clone(), preset.clone());
    Ok(json!({"name": name, "preset": preset}))
}

pub(super) fn print_set(s: &mut Session, p: &Value) -> R {
    let c = "print_set";
    only(c, p, &["name", "views", "add", "remove", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let sets: Vec<Value> = m
            .print_sets
            .iter()
            .map(|(name, set)| {
                let views: Vec<Value> = set
                    .views
                    .iter()
                    .filter_map(|g| {
                        let id = m.elements.id(*g)?;
                        let kind = crate::export::kind_of(m, Some(id))?;
                        Some(json!({"id": id, "title": crate::export::title(m, Some(id), kind)}))
                    })
                    .collect();
                json!({"name": name, "id": m.library.id(&LibKind::PrintSet, name), "views": views})
            })
            .collect();
        return Ok(json!({"print_sets": sets}));
    };
    // A list of views, each a printable element, as GUIDs.
    let list = |m: &Model, key: &str| -> Result<Option<Vec<Guid>>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(Value::Array(a)) if a.len() <= crate::printset::MAX_VIEWS => a
                .iter()
                .map(|v| {
                    let id = export_source(c, m, v)?.ok_or_else(|| bad(c, "the whole project isn't a view a print set can hold"))?;
                    let g = m.elements.guid(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
                    if !crate::printset::printable(m, g) {
                        return Err(bad(c, format!("element {id} isn't a view, a sheet or a schedule a print set can hold")));
                    }
                    Ok(g)
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some),
            Some(v) => Err(bad(c, format!("`{key}` must be a list of up to {} view ids, got {v}", crate::printset::MAX_VIEWS))),
            None => Ok(None),
        }
    };
    let views = list(&s.model, "views")?;
    let add = list(&s.model, "add")?;
    let remove = list(&s.model, "remove")?;
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.print_sets.remove(&name).is_none() {
            return Err(bad(c, format!("there's no print set `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let was = m.print_sets.get(&name).cloned();
    let mut set = match (views, was) {
        (Some(views), _) => crate::printset::PrintSet { views },
        (None, Some(was)) => was,
        (None, None) => return Err(bad(c, format!("there's no print set `{name}`; a new one needs `views`"))),
    };
    for g in add.unwrap_or_default() {
        if !set.views.contains(&g) {
            set.views.push(g);
        }
    }
    if let Some(remove) = remove {
        set.views.retain(|g| !remove.contains(g));
    }
    let mut seen = BTreeSet::new();
    set.views.retain(|g| seen.insert(*g));
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.print_sets.contains_key(&to) {
                return Err(bad(c, format!("there's already a print set `{to}`")));
            }
            m.print_sets.remove(&name);
            rename_entry(m, &LibKind::PrintSet, &name, &to);
            to
        }
        _ => name,
    };
    set.check(&name).map_err(|e| bad(c, e))?;
    if !m.print_sets.contains_key(&name) && m.print_sets.len() >= crate::printset::MAX_SETS {
        return Err(bad(c, format!("the project holds up to {} print sets", crate::printset::MAX_SETS)));
    }
    let count = set.views.len();
    m.print_sets.insert(name.clone(), set);
    Ok(json!({"name": name, "views": count}))
}

pub(super) fn publish_set(s: &mut Session, p: &Value) -> R {
    let c = "publish_set";
    only(c, p, &["name", "folder", "folders", "overwrite", "rename", "duplicate", "delete", "timings"])?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let sets: Vec<Value> = m
            .publish_sets
            .iter()
            .map(|(name, set)| {
                json!({"name": name, "id": m.library.id(&LibKind::PublishSet, name), "folder": set.folder, "overwrite": set.overwrite,
                    "folders": set.folders})
            })
            .collect();
        return Ok(json!({"publish_sets": sets}));
    };
    // The folders given: each print set one the project has, each format one this exports to, by its id.
    let folders = match p.get("folders") {
        v if absent(v) => None,
        Some(v) => {
            let mut folders: Vec<crate::publish::Folder> =
                serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`folders` is a list of {{name, entries}}: {e}")))?;
            for e in folders.iter_mut().flat_map(|f| &mut f.entries) {
                e.print_set = e.print_set.trim().to_string();
                if !s.model.print_sets.contains_key(&e.print_set) {
                    return Err(bad(c, format!("there's no print set `{}`; `print_set` makes one", e.print_set)));
                }
                let format = s.exports.find(&e.format).map_err(|why| bad(c, why))?;
                if format.status() == crate::export::Status::Planned {
                    return Err(bad(c, format!("{} export isn't written yet", format.label())));
                }
                e.format = format.id().to_string();
            }
            Some(folders)
        }
        None => None,
    };
    let folder = string(c, p, "folder")?;
    let overwrite = if absent(p.get("overwrite")) { None } else { Some(flag(c, p, "overwrite")?) };
    let rename = name_param(c, p, "rename")?;
    let duplicate = name_param(c, p, "duplicate")?;
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.publish_sets.remove(&name).is_none() {
            return Err(bad(c, format!("there's no publishing set `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let room = |m: &Model| {
        if m.publish_sets.len() >= crate::publish::MAX_SETS {
            return Err(bad(c, format!("the project holds up to {} publishing sets", crate::publish::MAX_SETS)));
        }
        Ok(())
    };
    if let Some(to) = duplicate {
        let set = m.publish_sets.get(&name).cloned().ok_or_else(|| bad(c, format!("there's no publishing set `{name}`")))?;
        if m.publish_sets.contains_key(&to) {
            return Err(bad(c, format!("there's already a publishing set `{to}`")));
        }
        room(m)?;
        set.check(&to).map_err(|e| bad(c, e))?;
        let entries = set.len();
        m.publish_sets.insert(to.clone(), set);
        return Ok(json!({"name": to, "entries": entries}));
    }
    let mut set = match m.publish_sets.get(&name) {
        Some(was) => was.clone(),
        None => {
            room(m)?;
            crate::publish::PublishSet::default()
        }
    };
    if let Some(folders) = folders {
        set.folders = folders;
    }
    if let Some(folder) = folder {
        set.folder = folder.trim().to_string();
    }
    if let Some(overwrite) = overwrite {
        set.overwrite = overwrite;
    }
    if let Some(timings) = p.get("timings") {
        let timings: Vec<crate::publish::TimedEntry> =
            serde_json::from_value(timings.clone()).map_err(|e| bad(c, format!("`timings` is a list of completed exports: {e}")))?;
        set.record_times(&timings);
    }
    let name = match rename {
        Some(to) if to != name => {
            if m.publish_sets.contains_key(&to) {
                return Err(bad(c, format!("there's already a publishing set `{to}`")));
            }
            if m.publish_sets.remove(&name).is_none() {
                return Err(bad(c, format!("there's no publishing set `{name}` to rename")));
            }
            rename_entry(m, &LibKind::PublishSet, &name, &to);
            to
        }
        _ => name,
    };
    set.check(&name).map_err(|e| bad(c, e))?;
    let entries = set.len();
    m.publish_sets.insert(name.clone(), set);
    Ok(json!({"name": name, "entries": entries}))
}

pub(super) fn publish(s: &mut Session, p: &Value) -> R {
    let c = "publish";
    only(c, p, &["name", "folder"])?;
    let name = name_param(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required: a publishing set (`publish_set` lists them)"))?;
    let set = s.model.publish_sets.get(&name).ok_or_else(|| bad(c, format!("there's no publishing set `{name}`")))?;
    let given = string(c, p, "folder")?.map(PathBuf::from);
    let root = set.root(s.path.as_deref(), given.as_deref()).map_err(|e| bad(c, e))?;
    let report = crate::publish::run(&s.model, &s.exports, &name, &root, &crate::export::Ctx::quiet()).map_err(|e| bad(c, e))?;
    if report.written.is_empty() {
        let why: Vec<String> = report.failed.iter().map(|f| format!("{}: {}", f.of, f.error)).collect();
        return Err(bad(c, format!("nothing was written; {}", why.join("; "))));
    }
    if s.read_only.is_none()
        && !report.published.is_empty()
        && let Some(set) = s.model_mut().publish_sets.get_mut(&name)
    {
        set.record_times(&report.published);
    }
    Ok(json!(report))
}

/// A number of `unit` under `key`, finite and of any size: the setting's own check says how large it may be.
pub(super) fn amount(c: &str, p: &Value, key: &str, unit: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => {
            v.as_f64().filter(|x| x.is_finite()).map(Some).ok_or_else(|| bad(c, format!("`{key}` must be a number of {unit}, got {v}")))
        }
        None => Ok(None),
    }
}

/// A whole number under `key`, from 0 to 255.
pub(super) fn small(c: &str, p: &Value, key: &str) -> Result<Option<u8>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a whole number from 0 to 255, got {v}"))),
        None => Ok(None),
    }
}

/// The text under `key` to set: none when it isn't given (what it was stays), none inside when it is "" (taken away).
pub(super) fn clearable(c: &str, p: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    Ok(string(c, p, key)?.map(|t| Some(t.trim().to_string()).filter(|t| !t.is_empty())))
}

pub(super) fn voltage(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{MAX_VOLTAGES, Voltage};
    let c = "voltage";
    only(c, p, &["name", "nominal", "min", "max", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"voltages": s.model.voltages}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if !m.voltages.contains_key(&name) {
            return Err(bad(c, format!("there's no voltage `{name}`")));
        }
        if let Some((system, _)) = m.distribution_systems.iter().find(|(_, d)| d.voltage_names().any(|v| *v == name)) {
            return Err(bad(c, format!("voltage `{name}` is one distribution system `{system}` supplies: change or delete that first")));
        }
        m.voltages.remove(&name);
        crate::electrical::to_codes(m, "voltages", &name, None);
        return Ok(json!({"deleted": name}));
    }
    let was = m.voltages.get(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no voltage `{name}` to rename")));
    }
    let nominal = match (amount(c, p, "nominal", "volts")?, &was) {
        (Some(n), _) => n,
        (None, Some(w)) => w.nominal,
        (None, None) => return Err(bad(c, "`nominal` (volts) is required for a new voltage")),
    };
    let band = Voltage::around(nominal);
    let v = Voltage {
        nominal,
        min: amount(c, p, "min", "volts")?.or(was.as_ref().map(|w| w.min)).unwrap_or(band.min),
        max: amount(c, p, "max", "volts")?.or(was.as_ref().map(|w| w.max)).unwrap_or(band.max),
    };
    let name = match rename {
        Some(to) if to != name => {
            if m.voltages.contains_key(&to) {
                return Err(bad(c, format!("there's already a voltage `{to}`")));
            }
            m.voltages.remove(&name);
            let supplying: Vec<String> =
                m.distribution_systems.iter().filter(|(_, d)| d.voltage_names().any(|v| *v == name)).map(|(k, _)| k.clone()).collect();
            rename_entry(m, &LibKind::Voltage, &name, &to);
            crate::electrical::to_codes(m, "voltages", &name, None);
            // The systems that name it name it again in the code, as they do in the project.
            for k in supplying {
                if let Some(d) = m.distribution_systems.get(&k).cloned() {
                    crate::electrical::to_codes(m, "distribution_systems", &k, Some(json!(d)));
                }
            }
            to
        }
        _ => name,
    };
    v.check(&name).map_err(|e| bad(c, e))?;
    if !m.voltages.contains_key(&name) && m.voltages.len() >= MAX_VOLTAGES {
        return Err(bad(c, format!("the project holds up to {MAX_VOLTAGES} voltages")));
    }
    m.voltages.insert(name.clone(), v.clone());
    crate::electrical::to_codes(m, "voltages", &name, Some(json!(v)));
    Ok(json!({"name": name, "voltage": v}))
}

pub(super) fn distribution_system(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{DistributionSystem, MAX_SYSTEMS};
    let c = "distribution_system";
    only(c, p, &["name", "phases", "wires", "l_l", "l_n", "l_g", "ground", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"distribution_systems": s.model.distribution_systems}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if !m.distribution_systems.contains_key(&name) {
            return Err(bad(c, format!("there's no distribution system `{name}`")));
        }
        let boards = m.panels_in(&name);
        if let Some(first) = boards.first() {
            let more = if boards.len() > 1 { format!(" and {} more", boards.len() - 1) } else { String::new() };
            return Err(bad(c, format!("distribution system `{name}` is the one board {first}{more} is on: change that first")));
        }
        m.distribution_systems.remove(&name);
        crate::electrical::to_codes(m, "distribution_systems", &name, None);
        return Ok(json!({"deleted": name}));
    }
    let was = m.distribution_systems.get(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no distribution system `{name}` to rename")));
    }
    let phases = small(c, p, "phases")?
        .or(was.as_ref().map(|w| w.phases))
        .ok_or_else(|| bad(c, "`phases` (1, 2 or 3) is required for a new distribution system"))?;
    let wires = small(c, p, "wires")?
        .or(was.as_ref().map(|w| w.wires))
        .ok_or_else(|| bad(c, "`wires` (the line conductors and the neutral) is required for a new distribution system"))?;
    let (l_l, l_n, l_g, ground) = was.map(|w| (w.l_l, w.l_n, w.l_g, w.ground)).unwrap_or_default();
    let d = DistributionSystem {
        phases,
        wires,
        l_l: clearable(c, p, "l_l")?.unwrap_or(l_l),
        l_n: clearable(c, p, "l_n")?.unwrap_or(l_n),
        l_g: clearable(c, p, "l_g")?.unwrap_or(l_g),
        ground: clearable(c, p, "ground")?.unwrap_or(ground),
    };
    let name = match rename {
        Some(to) if to != name => {
            if m.distribution_systems.contains_key(&to) {
                return Err(bad(c, format!("there's already a distribution system `{to}`")));
            }
            m.distribution_systems.remove(&name);
            rename_entry(m, &LibKind::DistributionSystem, &name, &to);
            crate::electrical::to_codes(m, "distribution_systems", &name, None);
            to
        }
        _ => name,
    };
    d.check(&name, &m.voltages).map_err(|e| bad(c, e))?;
    if !m.distribution_systems.contains_key(&name) && m.distribution_systems.len() >= MAX_SYSTEMS {
        return Err(bad(c, format!("the project holds up to {MAX_SYSTEMS} distribution systems")));
    }
    m.distribution_systems.insert(name.clone(), d.clone());
    crate::electrical::to_codes(m, "distribution_systems", &name, Some(json!(d)));
    Ok(json!({"name": name, "distribution_system": d}))
}

pub(super) fn wire_type(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{MATERIALS, MAX_SIZES, MAX_WIRE_TYPES, WireSize, WireType};
    let c = "wire_type";
    only(c, p, &["name", "material", "temperature", "insulation", "note", "sizes", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"wire_types": s.model.wire_types}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.wire_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no wire type `{name}`")));
        }
        crate::electrical::to_codes(m, "wire_types", &name, None);
        return Ok(json!({"deleted": name}));
    }
    let was = m.wire_types.get(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no wire type `{name}` to rename")));
    }
    let material = string(c, p, "material")?
        .or(was.as_ref().map(|w| w.material.clone()))
        .ok_or_else(|| bad(c, format!("`material` ({}) is required for a new wire type", MATERIALS.join(", "))))?;
    let temperature = amount(c, p, "temperature", "°C")?
        .or(was.as_ref().map(|w| w.temperature))
        .ok_or_else(|| bad(c, "`temperature` (°C) is required for a new wire type"))?;
    let insulation = string(c, p, "insulation")?
        .or(was.as_ref().map(|w| w.insulation.clone()))
        .ok_or_else(|| bad(c, "`insulation` is required for a new wire type"))?;
    let note = string(c, p, "note")?.or(was.as_ref().map(|w| w.note.clone())).unwrap_or_default();
    let sizes: Vec<WireSize> = match p.get("sizes") {
        Some(v) if !absent(Some(v)) => {
            if v.as_array().is_some_and(|rows| rows.len() > MAX_SIZES) {
                return Err(bad(c, format!("`sizes` holds up to {MAX_SIZES} rows")));
            }
            serde_json::from_value(v.clone())
                .map_err(|e| bad(c, format!("`sizes` must be a list of {{section, ampacity, label?}}: {e}")))?
        }
        _ => was.map(|w| w.sizes).ok_or_else(|| bad(c, "`sizes` [{section, ampacity}, …] is required for a new wire type"))?,
    };
    let w = WireType { material, temperature, insulation, note, sizes };
    let name = match rename {
        Some(to) if to != name => {
            if m.wire_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a wire type `{to}`")));
            }
            m.wire_types.remove(&name);
            rename_entry(m, &LibKind::WireType, &name, &to);
            crate::electrical::to_codes(m, "wire_types", &name, None);
            to
        }
        _ => name,
    };
    w.check(&name).map_err(|e| bad(c, e))?;
    if !m.wire_types.contains_key(&name) && m.wire_types.len() >= MAX_WIRE_TYPES {
        return Err(bad(c, format!("the project holds up to {MAX_WIRE_TYPES} wire types")));
    }
    m.wire_types.insert(name.clone(), w.clone());
    crate::electrical::to_codes(m, "wire_types", &name, Some(json!(w)));
    Ok(json!({"name": name, "wire_type": w}))
}

/// What a command is asked to do with a value that may be unset: leave it, take it away (`""`) or set it.
pub(super) enum Change<T> {
    Keep,
    Clear,
    Set(T),
}

impl<T> Change<T> {
    fn apply(self, to: &mut Option<T>) {
        match self {
            Change::Keep => {}
            Change::Clear => *to = None,
            Change::Set(v) => *to = Some(v),
        }
    }
}

/// `key` of `p` as a [`Change`]: not given, `""`, or what `parse` makes of it (`what`, said when it makes nothing).
pub(super) fn change<T>(c: &str, p: &Value, key: &str, what: &str, parse: impl FnOnce(&Value) -> Option<T>) -> Result<Change<T>, String> {
    match p.get(key) {
        v if absent(v) => Ok(Change::Keep),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(Change::Clear),
        Some(v) => parse(v).map(Change::Set).ok_or_else(|| bad(c, format!("`{key}` must be {what}, or \"\" to take it away, got {v}"))),
        None => Ok(Change::Keep),
    }
}

/// `demand_factors`: the share of the load of the circuits of a classification that counts.
pub(super) fn demand_factors(s: &mut Session, p: &Value) -> R {
    const MAX_CLASSES: usize = 256;
    let c = "demand_factors";
    only(c, p, &["class", "factor", "delete"])?;
    let Some(class) = name_param(c, p, "class")? else {
        return Ok(json!({"demand_factors": s.model.demand_factors}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.demand_factors.remove(&class).is_none() {
            return Err(bad(c, format!("there's no demand factor for `{class}`")));
        }
        return Ok(json!({"deleted": class}));
    }
    let was = m.demand_factors.get(&class).copied();
    let factor = amount(c, p, "factor", "a share of the load")?
        .or(was)
        .ok_or_else(|| bad(c, "`factor` (above 0 up to 1) is required for a class that has none"))?;
    if !m.demand_factors.contains_key(&class) && m.demand_factors.len() >= MAX_CLASSES {
        return Err(bad(c, format!("the project holds demand factors for up to {MAX_CLASSES} classes")));
    }
    m.demand_factors.insert(class.clone(), factor);
    Ok(json!({"class": class, "factor": factor}))
}

/// What a panel schedule says, as the commands return it.
pub(super) fn panel_schedule_json(m: &Model, id: Id) -> R {
    use crate::panel_schedule as ps;
    let Some(Element::PanelSchedule(v)) = m.elements.get(id) else {
        return Err(format!("panel_schedule: element {id} is not a panel schedule"));
    };
    let l = ps::layout(m, v).map_err(|e| format!("panel_schedule: {e}"))?;
    let kind = |k: ps::Kind| match k {
        ps::Kind::Circuit => "circuit",
        ps::Kind::Continues => "continues",
        ps::Kind::Spare => "spare",
        ps::Kind::Space => "space",
    };
    let rows: Vec<Value> =
        l.rows.iter().map(|r| json!({"slot": r.slot, "kind": kind(r.kind), "circuit": r.circuit, "cells": r.cells})).collect();
    let s = &l.summary;
    Ok(json!({
        "id": id,
        "name": v.name,
        "panel": m.elements.id(v.panel),
        "template": v.template,
        "header": l.header,
        "columns": l.columns,
        "rows": rows,
        "summary": {
            "classes": s.classes.iter().map(|k| json!({"class": k.class, "installed_va": k.installed_va, "factor": k.factor, "demand_va": k.demand_va})).collect::<Vec<_>>(),
            "phases": s.phases.iter().map(|k| json!({"phase": k.phase.to_string(), "installed_va": k.installed_va, "demand_va": k.demand_va, "current_a": k.current_a})).collect::<Vec<_>>(),
            "installed_va": s.installed_va,
            "demand_va": s.demand_va,
            "current_a": s.current_a,
        },
        "notes": l.notes,
    }))
}

pub(super) const PANEL_SCHEDULE_OPTIONS: &[&str] = &["name", "template", "show_spare", "show_space", "phase_columns", "scale", "notes"];
pub(super) const PANEL_SCHEDULE_EDITS: &[&str] = &["circuit", "description", "breaker", "phase", "demand_factor", "slot", "mark", "poles"];

pub(super) fn panel_schedule(s: &mut Session, p: &Value) -> R {
    use crate::electrical;
    use crate::panel_schedule::PanelSchedule;
    let c = "panel_schedule";
    let mut keys = vec!["id", "panel"];
    keys.extend(PANEL_SCHEDULE_OPTIONS);
    keys.extend(PANEL_SCHEDULE_EDITS);
    only(c, p, &keys)?;
    let given = |k: &str| !absent(p.get(k));
    let m = &s.model;
    // The options it is asked to have.
    let optional_flag = |key: &str| -> Result<Option<bool>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
            None => Ok(None),
        }
    };
    let (name, template, notes) = (name_param(c, p, "name")?, string(c, p, "template")?, string(c, p, "notes")?);
    let (spare, space, phases, scale) = (
        optional_flag("show_spare")?,
        optional_flag("show_space")?,
        optional_flag("phase_columns")?,
        amount(c, p, "scale", "times its size")?,
    );
    let apply = |v: &mut PanelSchedule| {
        if let Some(n) = &name {
            v.name = n.clone();
        }
        if let Some(t) = &template {
            v.template = t.trim().to_lowercase();
        }
        if let Some(b) = spare {
            v.show_spare = b;
        }
        if let Some(b) = space {
            v.show_space = b;
        }
        if let Some(b) = phases {
            v.phase_columns = b;
        }
        if let Some(x) = scale {
            v.scale = x;
        }
        if let Some(n) = &notes {
            v.notes = n.clone();
        }
    };
    let Some(idv) = p.get("id").filter(|v| !v.is_null()) else {
        // Made.
        if PANEL_SCHEDULE_EDITS.iter().any(|k| given(k)) {
            return Err(bad(
                c,
                "`circuit`, `slot` and the keys that change a circuit need the `id` of the panel schedule they are edited in",
            ));
        }
        let board = match p.get("panel") {
            v if absent(v) => return Err(bad(c, "`panel` (a distribution board) is required, or the `id` of a panel schedule")),
            Some(v) => element_id(c, m, v)?,
            None => return Err(bad(c, "`panel` is required")),
        };
        electrical::board(m, board).ok_or_else(|| bad(c, format!("element {board} is not a distribution board")))?;
        let mut v = PanelSchedule::new(String::new(), m.guid(board));
        apply(&mut v);
        if name.is_none() {
            v.name = m.free_view_name(&format!("Panel Schedule {board}"), false);
        }
        let id = s.model_mut().insert(Element::PanelSchedule(v));
        return panel_schedule_json(&s.model, id);
    };
    let id = element_id(c, m, idv)?;
    let Some(Element::PanelSchedule(old)) = m.elements.get(id) else { return Err(bad(c, format!("element {id} is not a panel schedule"))) };
    let board = m.elements.id(old.panel).ok_or_else(|| bad(c, "its board is gone"))?;
    let editing = PANEL_SCHEDULE_EDITS.iter().any(|k| given(k));
    let options = PANEL_SCHEDULE_OPTIONS.iter().any(|k| given(k)) || given("panel");
    if editing && options {
        return Err(bad(c, "change the schedule's options, or edit a circuit in it, in separate calls"));
    }
    if options {
        let mut v = old.clone();
        if let Some(b) = p.get("panel").filter(|v| !v.is_null()) {
            let nb = element_id(c, m, b)?;
            electrical::board(m, nb).ok_or_else(|| bad(c, format!("element {nb} is not a distribution board")))?;
            v.panel = m.guid(nb);
        }
        apply(&mut v);
        s.model_mut().elements.insert(id, Element::PanelSchedule(v));
        return panel_schedule_json(&s.model, id);
    }
    if !editing {
        return panel_schedule_json(m, id);
    }
    // A slot made a spare or a space.
    if given("mark") {
        let slot = match p.get("slot") {
            Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n >= 1),
            None => None,
        }
        .ok_or_else(|| bad(c, "`slot` (a whole number from 1) is required to mark"))?;
        let by_slot = electrical::occupied(m, board);
        let held = by_slot.get(&slot).copied();
        let holds_devices = |cid: Id| matches!(m.elements.get(cid), Some(Element::Circuit(x)) if !x.devices.is_empty());
        match (p.get("mark").and_then(Value::as_str), held) {
            (Some("spare"), None) => {
                let mut q = json!({"panel": board, "devices": [], "number": slot});
                if let Some(n) = small(c, p, "poles")? {
                    q["poles"] = json!(n);
                }
                circuit_of_model(s, &q)?;
            }
            (Some("spare"), Some(cid)) if !holds_devices(cid) => {}
            (Some("space"), None) => {}
            (Some("space"), Some(cid)) if !holds_devices(cid) => {
                s.model_mut().elements.remove(cid);
            }
            (Some("spare" | "space"), Some(cid)) => {
                return Err(bad(
                    c,
                    format!(
                        "slot {slot} is circuit {cid}'s, which holds devices: take them out first (`circuit` `remove`), or move the circuit"
                    ),
                ));
            }
            _ => return Err(bad(c, "`mark` is `spare` or `space`")),
        }
        return panel_schedule_json(&s.model, id);
    }
    // A circuit edited in the view.
    if given("poles") {
        return Err(bad(c, "`poles` only goes with `mark: spare`; change a circuit's poles with `circuit`"));
    }
    let target = match p.get("circuit") {
        v if absent(v) => return Err(bad(c, "`circuit` (the circuit to edit) is required")),
        Some(v) => element_id(c, m, v)?,
        None => return Err(bad(c, "`circuit` is required")),
    };
    let Some(Element::Circuit(x)) = m.elements.get(target) else { return Err(bad(c, format!("element {target} is not a circuit"))) };
    if x.panel != old.panel {
        return Err(bad(c, format!("circuit {target} is not on board {board}")));
    }
    let mut q = json!({"id": target});
    for (from, to) in [("description", "name"), ("breaker", "rating"), ("demand_factor", "demand_factor")] {
        if let Some(v) = p.get(from).filter(|v| !v.is_null()) {
            q[to] = v.clone();
        }
    }
    if given("slot") && given("phase") {
        return Err(bad(c, "give a `slot` or a `phase`, not both: a phase picks the slot"));
    }
    if let Some(v) = p.get("slot").filter(|v| !v.is_null()) {
        q["number"] = v.clone();
    }
    if let Some(v) = p.get("phase").filter(|v| !v.is_null()) {
        let phases =
            electrical::board_phases(m, board).ok_or_else(|| bad(c, format!("board {board} has no distribution system, so no phases")))?;
        let letter = v.as_str().map(|t| t.trim().to_uppercase());
        let want = (0..phases).find(|k| letter.as_deref() == Some(electrical::phase_letter(*k).to_string().as_str())).ok_or_else(|| {
            bad(
                c,
                format!(
                    "`phase` is one of {}, not {v}",
                    (0..phases).map(|k| electrical::phase_letter(k).to_string()).collect::<Vec<_>>().join(", ")
                ),
            )
        })?;
        if electrical::slot_phase(x.number, phases) != want {
            let n = electrical::free_number(m, board, x.poles, Some(want), Some(target)).ok_or_else(|| {
                bad(
                    c,
                    format!(
                        "board {board} has no free slots for a circuit of {} pole(s) that start on phase {}",
                        x.poles,
                        electrical::phase_letter(want)
                    ),
                )
            })?;
            q["number"] = json!(n);
        }
    }
    circuit_of_model(s, &q)?;
    panel_schedule_json(&s.model, id)
}

pub(super) fn panel(s: &mut Session, p: &Value) -> R {
    use crate::electrical;
    let c = "panel";
    only(c, p, &["id", "distribution", "mains", "slots", "supply_from"])?;
    let m = &s.model;
    let Some(given) = p.get("id").filter(|v| !absent(Some(v))) else {
        if p.as_object().is_some_and(|o| !o.is_empty()) {
            return Err(bad(c, "`id` is required: the board to change (give none to list the boards)"));
        }
        let boards: Vec<Value> =
            m.elements.iter().filter_map(|(id, _)| electrical::board(m, *id)).map(|(id, _)| board_json(m, id)).collect();
        return Ok(json!({"panels": boards}));
    };
    let id = serde_json::from_value::<Guid>(given.clone())
        .ok()
        .and_then(|g| m.elements.id(g))
        .ok_or_else(|| bad(c, format!("no element {given}")))?;
    let Some((_, board)) = electrical::board(m, id) else {
        let what = match m.elements.get(id) {
            Some(Element::Component(comp)) => comp.family.clone(),
            Some(e) => e.category().to_string(),
            None => String::new(),
        };
        return Err(bad(c, format!("element {id} is a {what}, not electrical equipment: `panel` is for distribution boards")));
    };
    let mut data = board.panel.clone().unwrap_or_default();
    change(c, p, "distribution", "the name of a distribution system", |v| v.as_str().map(|t| t.trim().to_string()))?
        .apply(&mut data.distribution);
    change(c, p, "mains", "amperes", |v| v.as_f64().filter(|x| x.is_finite()))?.apply(&mut data.mains);
    change(c, p, "slots", "a whole number of breakers", |v| v.as_u64().and_then(|n| u32::try_from(n).ok()))?.apply(&mut data.slots);
    change(c, p, "supply_from", "the id or GUID of a board", |v| {
        serde_json::from_value::<Guid>(v.clone()).ok().and_then(|g| m.elements.id(g)).map(|i| m.guid(i))
    })?
    .apply(&mut data.supply_from);
    if let Some(Element::Component(comp)) = s.model_mut().elements.get_mut(id) {
        comp.panel = Some(data.clone()).filter(|d| !d.is_empty());
    }
    Ok(board_json(&s.model, id))
}

/// A distribution board as `panel` says it: its data, the board that supplies it by id, and the boards it feeds.
pub(super) fn board_json(m: &Model, id: Id) -> Value {
    let Some((_, comp)) = crate::electrical::board(m, id) else { return Value::Null };
    let data = comp.panel.clone().unwrap_or_default();
    let totals = crate::electrical::board_totals(m, id);
    json!({
        "id": id, "family": comp.family, "type": comp.type_name,
        "distribution": data.distribution, "mains": data.mains, "slots": data.slots,
        "supply_from": data.supply_from.and_then(|g| m.elements.id(g)), "feeds": m.panel_feeds(id),
        "circuits": crate::electrical::circuits_of(m, id),
        "installed_va": totals.as_ref().map(|t| t.installed_va), "demand_va": totals.as_ref().map(|t| t.demand_va),
        "current_a": totals.as_ref().and_then(|t| t.current_a),
    })
}

/// `[x, y, z]` under `key`, mm, within the map's bounds.
pub(super) fn shared3(c: &str, p: &Value, key: &str) -> Result<Option<[f64; 3]>, String> {
    use crate::model::MAX_MAP;
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_array()
            .and_then(|a| match a.as_slice() {
                [x, y, z] => Some([x.as_f64()?, y.as_f64()?, z.as_f64()?]),
                _ => None,
            })
            .filter(|q| q.iter().all(|x| crate::coordinates::on_map(*x)))
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be [x, y, z] in mm, each within ±{MAX_MAP:e}, got {v}"))),
        None => Ok(None),
    }
}

/// A shared coordinate under `key`, mm.
pub(super) fn shared1(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    use crate::model::MAX_MAP;
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| crate::coordinates::on_map(*x))
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a number of mm within ±{MAX_MAP:e}, got {v}"))),
        None => Ok(None),
    }
}

/// An angle to true north under `key`, degrees.
pub(super) fn north_angle(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match amount(c, p, key, "degrees")? {
        Some(a) if a.abs() > 360.0 => Err(bad(c, format!("`{key}` must be degrees from -360 to 360, got {a}"))),
        a => Ok(a),
    }
}

/// Reset Coordinates: the active location back on the internal origin (no offset, no turn, a scale of 1), both points on it,
/// and every link placed by base points or by shared coordinates pinned by hand where it stands now, so none moves.
pub(super) fn reset_coordinates(s: &mut Session) -> R {
    let c = "coordinates";
    let m = &s.model;
    let mut pinned = Vec::new();
    for (id, e) in &m.elements {
        let Element::Link(l) = e else { continue };
        if l.by == crate::link::By::Manual {
            continue;
        }
        // Where it stands: worked out from its file, else where it stood when it was last loaded, as the project remembers.
        let (at, angle, raised) = match (m.loaded.get(&l.path), l.placed) {
            (Some(other), _) => crate::link::placement(m, l, other),
            (None, Some(p)) => (p.at, p.angle, p.raised),
            (None, None) => {
                return Err(bad(
                    c,
                    format!("link `{}` has never been loaded, so where it stands isn't known: `reload` it first, or delete it", l.name),
                ));
            }
        };
        pinned
            .push((*id, crate::model::Link { by: crate::link::By::Manual, at, angle, raised, location: None, placed: None, ..l.clone() }));
    }
    let m = s.model_mut();
    for (id, l) in pinned {
        m.elements.insert(id, Element::Link(l));
    }
    m.coordinates.base = [0.0; 3];
    m.coordinates.survey = [0.0; 3];
    // The active site on the internal origin, its map system kept.
    let g = crate::model::Georeference { eastings: 0.0, northings: 0.0, height: 0.0, rotation: 0.0, scale: 1.0, ..m.site().clone() };
    m.set_site(g);
    Ok(s.model.coordinates_report())
}

pub(super) fn coordinates(s: &mut Session, p: &Value) -> R {
    use crate::coordinates::Move;
    let c = "coordinates";
    only(c, p, &["base", "survey", "move", "acquire", "reset"])?;
    if flag(c, p, "reset")? {
        return reset_coordinates(s);
    }
    if let Some(from) = id_opt(c, p, "acquire")? {
        let m = &s.model;
        let mut g = m.site().clone();
        match m.elements.get(from) {
            Some(Element::CadImport(ci)) => {
                // A drawing's own coordinates are the map's: where its origin stands, the shared coordinates are its, in mm,
                // and its axes the map's. The elevation stays.
                let z = m.elevation(ci.level);
                let shared = [ci.origin.0 * ci.scale, ci.origin.1 * ci.scale, g.to_shared([ci.at.0, ci.at.1, z])[2]];
                g.rotation = -ci.angle;
                g.specify([ci.at.0, ci.at.1, z], shared);
            }
            Some(Element::Link(l)) => {
                let other = m.loaded.get(&l.path).ok_or_else(|| bad(c, format!("link `{}` isn't loaded: `reload` it first", l.name)))?;
                // Where its origin stands here, its shared coordinates are this project's from now on.
                let (at, angle, dz) = crate::link::placement(m, l, other);
                let theirs = l.location.as_deref().and_then(|n| other.site_named(n)).unwrap_or(other.site());
                (g.rotation, g.scale) = (theirs.rotation - angle, theirs.scale);
                // Its map system comes with it, where it names one.
                if !theirs.crs.is_empty() {
                    g = crate::model::Georeference { eastings: 0.0, northings: 0.0, height: 0.0, ..theirs.clone() };
                    (g.rotation, g.scale) = (theirs.rotation - angle, theirs.scale);
                }
                g.specify([at.0, at.1, dz], theirs.to_shared([0.0; 3]));
            }
            _ => {
                return Err(bad(
                    c,
                    format!("`acquire` takes a link or a CAD drawing placed in the project, and element {from} is neither"),
                ));
            }
        }
        g.rotation = (g.rotation + 180.0).rem_euclid(360.0) - 180.0;
        g.check().map_err(|e| bad(c, e))?;
        let m = s.model_mut();
        m.set_site(g);
        let mut r = m.coordinates_report();
        r["acquired"] = json!({"from": from, "location": m.frames().location()});
        return Ok(r);
    }
    let base = match p.get("base") {
        v if absent(v) => None,
        Some(v) => Some(point3(v).ok_or_else(|| bad(c, format!("`base` must be [x, y, z] in mm, got {v}")))?),
        None => None,
    };
    let survey = match p.get("survey") {
        v if absent(v) => None,
        Some(v) => Some(point3(v).ok_or_else(|| bad(c, format!("`survey` must be [x, y, z] in mm, got {v}")))?),
        None => None,
    };
    let how = match string(c, p, "move")?.as_deref() {
        None | Some("point") => Move::Point,
        Some("system") => Move::System,
        Some(other) => {
            return Err(bad(c, format!("`move` is point (the point alone) or system (the shared system with it), not `{other}`")));
        }
    };
    if base.is_some() || survey.is_some() {
        let m = s.model_mut();
        if let Some(b) = base {
            m.coordinates.base = b;
        }
        if let Some(sv) = survey {
            m.move_survey(sv, how);
        }
    }
    Ok(s.model.coordinates_report())
}

pub(super) fn location(s: &mut Session, p: &Value) -> R {
    use crate::coordinates::MAX_LOCATIONS;
    let c = "location";
    only(
        c,
        p,
        &["name", "east", "north", "elevation", "angle", "scale", "rename", "activate", "delete", "shift", "latitude", "longitude", "crs"],
    )?;
    let name = name_param(c, p, "name")?;
    let shift = shared3(c, p, "shift")?;
    let shifted = |g: &mut crate::model::Georeference, d: [f64; 3]| {
        g.eastings += d[0];
        g.northings += d[1];
        g.height += d[2];
    };
    let Some(name) = name else {
        if let Some(d) = shift {
            let m = s.model_mut();
            let mut g = m.site().clone();
            shifted(&mut g, d);
            g.check().map_err(|e| bad(c, e))?;
            m.set_site(g);
            for (n, g) in &mut m.coordinates.sites {
                shifted(g, d);
                g.check().map_err(|e| bad(c, format!("site `{n}`: {e}")))?;
            }
        }
        let r = s.model.coordinates_report();
        return Ok(json!({"active": r["active"], "locations": r["locations"]}));
    };
    let m = s.model_mut();
    let active = m.coordinates.active == name;
    if flag(c, p, "delete")? {
        if active {
            return Err(bad(c, format!("`{name}` is the active site; activate another first")));
        }
        if m.coordinates.sites.remove(&name).is_none() {
            return Err(bad(c, format!("there's no location `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let was = m.site_named(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no location `{name}` to rename")));
    }
    // A new one starts as a copy of the active one.
    let mut g = was.clone().unwrap_or_else(|| m.site().clone());
    // Its map system, as `georeference` takes one.
    if let Some(crs) = string(c, p, "crs")? {
        g.crs = crs.trim().to_string();
        if let Some(code) = crate::crs::code(&g.crs).filter(|code| crate::crs::known(*code)) {
            g.description = Some(crate::crs::lookup(code).map_err(|e| bad(c, e))?.name);
        } else if g.crs.is_empty() {
            g.description = None;
        }
    }
    if let Some(a) = north_angle(c, p, "angle")? {
        g.rotation = a;
    }
    if let Some(x) = amount(c, p, "scale", "grid over ground")? {
        g.scale = x;
    }
    // East, north and elevation are the Survey Point's, as Revit shows a site; the georeference is the internal origin's.
    let survey = m.coordinates.survey;
    let mut at = g.to_shared(survey);
    for (i, key) in ["east", "north", "elevation"].into_iter().enumerate() {
        if let Some(x) = shared1(c, p, key)? {
            at[i] = x;
        }
    }
    // Or put on the globe, through the site's map system.
    match (amount(c, p, "longitude", "degrees")?, amount(c, p, "latitude", "degrees")?) {
        (None, None) => {}
        (Some(lon), Some(lat)) => {
            let map = g.map().ok_or_else(|| {
                bad(c, "`latitude` and `longitude` need the site's map system: name a projected EPSG code with `georeference` (`crs`)")
            })?;
            (at[0], at[1]) = crate::crs::from_wgs84(map.code, lon, lat).map_err(|e| bad(c, e))?;
        }
        _ => return Err(bad(c, "`latitude` and `longitude` go together")),
    }
    g.specify(survey, at);
    if let Some(d) = shift {
        shifted(&mut g, d);
    }
    let name = match rename {
        Some(to) if to != name => {
            if m.site_named(&to).is_some() {
                return Err(bad(c, format!("there's already a location `{to}`")));
            }
            if let Some(kept) = m.coordinates.sites.remove(&name) {
                m.coordinates.sites.insert(to.clone(), kept);
            }
            // The active name is a reference to its library entry, so it follows.
            rename_entry(m, &LibKind::Location, &name, &to);
            to
        }
        _ => name,
    };
    g.check().map_err(|e| bad(c, format!("location `{name}`: {e}")))?;
    if was.is_none() && m.coordinates.sites.len() + 1 >= MAX_LOCATIONS {
        return Err(bad(c, format!("the project holds up to {MAX_LOCATIONS} locations")));
    }
    if active {
        m.set_site(g.clone());
    } else {
        m.coordinates.sites.insert(name.clone(), g.clone());
    }
    if flag(c, p, "activate")? {
        m.activate_site(&name);
    }
    let active = m.coordinates.active.clone();
    m.sync_library();
    let (id, guid) = (m.library.id(&LibKind::Location, &name), m.library.guid(&LibKind::Location, &name));
    Ok(json!({"name": name, "location": g.location(survey), "georeference": g, "active": active, "id": id, "guid": guid}))
}

pub(super) fn rotate_project_north(s: &mut Session, p: &Value) -> R {
    let c = "rotate_project_north";
    only(c, p, &["angle", "true_north", "about"])?;
    let angle = match (num(c, p, "angle")?, flag(c, p, "true_north")?) {
        (Some(a), false) if a.abs() <= 360.0 => a,
        (Some(a), false) => return Err(bad(c, format!("`angle` is degrees from -360 to 360, not {a}"))),
        (None, true) => s.model.site().rotation,
        (Some(_), true) => return Err(bad(c, "give `angle` or `true_north`, not both")),
        (None, false) => return Err(bad(c, "give `angle` (degrees, counter-clockwise) or `true_north: true`")),
    };
    let base = s.model.coordinates.base;
    let about = point_opt(c, p, "about")?.unwrap_or(P2(base[0], base[1]));
    let (sin, cos) = angle.to_radians().sin_cos();
    let turn = move |q: P2| {
        let d = q - about;
        about + P2(d.0 * cos - d.1 * sin, d.0 * sin + d.1 * cos)
    };
    let micro = |q: P2| micron(turn(q));
    let mo = Motion { map: &micro, slide: None, mirror: false };
    // What has a place in plan turns; what hasn't (levels, sheets, links worked out from the points) stays.
    let m = &s.model;
    let all: BTreeSet<Id> = m.elements.keys().copied().collect();
    let ids: Vec<Id> = all.iter().copied().filter(|id| transformed(c, m, *id, &mo, &all).is_ok()).collect();
    relocate(c, s, &ids, &mo, None)?;
    let m = s.model_mut();
    let co = &mut m.coordinates;
    for pt in [&mut co.base, &mut co.survey] {
        let q = turn(P2(pt[0], pt[1]));
        (pt[0], pt[1]) = (q.0, q.1);
    }
    let wrap = |a: f64| {
        let a = (a + 180.0).rem_euclid(360.0) - 180.0;
        if a.abs() < 1e-9 { 0.0 } else { a }
    };
    // Every site turns back by as much about the point that stays, so every point keeps its place in the world.
    let fixed = [about.0, about.1, 0.0];
    let turned = |g: &mut crate::model::Georeference| {
        let q = g.to_shared(fixed);
        g.rotation = wrap(g.rotation - angle);
        g.specify(fixed, q);
    };
    co.sites.values_mut().for_each(turned);
    let mut g = m.site().clone();
    turned(&mut g);
    m.set_site(g);
    for e in m.elements.values_mut() {
        if let Element::Link(l) = e
            && l.by == crate::link::By::Base
        {
            l.angle = wrap(l.angle + angle);
        }
    }
    Ok(json!({"angle": angle, "rotated": ids}))
}

pub(super) fn specify_coordinates(s: &mut Session, p: &Value) -> R {
    let c = "specify_coordinates";
    only(c, p, &["at", "east", "north", "elevation", "angle", "on", "level"])?;
    let picked = !absent(p.get("on")) || !absent(p.get("level"));
    let at = match p.get("at").and_then(Value::as_array).map(Vec::len) {
        Some(2) => {
            let q = point_req(c, p, "at")?;
            let on = match p.get("on") {
                v if absent(v) => None,
                Some(v) => Some(element_id(c, &s.model, v)?),
                None => None,
            };
            let level = match (on.and_then(|id| s.model.elements.get(id)).and_then(|e| s.model.level_of(e)), absent(p.get("level"))) {
                (Some(l), true) => l,
                _ => level_param(c, &s.model, p, "level")?,
            };
            let z = crate::coordinates::picked_z(&s.model, level, q, on);
            [q.0, q.1, z]
        }
        _ if picked => {
            return Err(bad(c, "`on` and `level` work out the height of a point picked in plan: give `at` as [x, y] with them"));
        }
        _ => point3_req(c, p, "at")?,
    };
    let need = |key: &str| shared1(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` (mm) is required")));
    let shared = [need("east")?, need("north")?, need("elevation")?];
    let mut g = s.model.site().clone();
    if let Some(a) = north_angle(c, p, "angle")? {
        g.rotation = a;
    }
    g.specify(at, shared);
    g.check().map_err(|e| bad(c, e))?;
    let m = s.model_mut();
    m.set_site(g);
    Ok(json!({"active": m.coordinates.active, "location": m.frames().location(), "georeference": m.georeference}))
}

pub(super) fn convert_coordinates(s: &mut Session, p: &Value) -> R {
    use crate::coordinates::{Frame, Frames};
    let c = "convert_coordinates";
    only(c, p, &["points", "from", "to", "location"])?;
    let frame = |key: &str| -> Result<Frame, String> {
        let f = string(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` ({}) is required", Frame::NAMES)))?;
        Frame::parse(&f).ok_or_else(|| bad(c, format!("`{key}` is one of {}, not `{f}`", Frame::NAMES)))
    };
    let (from, to) = (frame("from")?, frame("to")?);
    let a = p.get("points").and_then(Value::as_array).ok_or_else(|| bad(c, "`points` [[x, y, z], …] is required"))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`points` has more than {MAX_POINTS} points")));
    }
    let pts = a
        .iter()
        .map(|v| shared3(c, &json!({"p": v}), "p")?.ok_or_else(|| bad(c, format!("`points`: {v} is not a point [x, y, z] in mm"))))
        .collect::<Result<Vec<_>, _>>()?;
    let m = &s.model;
    let name = name_param(c, p, "location")?.unwrap_or_else(|| m.coordinates.active.clone());
    let site = m.site_named(&name).ok_or_else(|| {
        let names: Vec<&str> = std::iter::once(&m.coordinates.active).chain(m.coordinates.sites.keys()).map(String::as_str).collect();
        bad(c, format!("there's no location `{name}`; the project has {}", names.join(", ")))
    })?;
    let f = Frames { co: &m.coordinates, site };
    let out: Vec<[f64; 3]> = pts.into_iter().map(|q| f.convert(q, from, to)).collect::<Result<_, _>>().map_err(|e| bad(c, e))?;
    if out.iter().flatten().any(|x| !crate::coordinates::on_map(*x)) {
        return Err(bad(c, "a point lands past the coordinates' bounds"));
    }
    Ok(json!({"points": out, "from": string(c, p, "from")?, "to": string(c, p, "to")?, "location": name}))
}

pub(super) fn wall(s: &mut Session, p: &Value) -> R {
    let c = "wall";
    let mut pts = points(c, p, "points")?;
    if pts.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "wall")?;
    let height = num(c, p, "height")?;
    let top_level = match p.get("top_level") {
        v if absent(v) => height.is_none().then(|| m.level_above(level)).flatten(),
        _ => Some(level_param(c, m, p, "top_level")?),
    };
    let base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
    let top_offset = num(c, p, "top_offset")?.unwrap_or(0.0);
    let height = height.unwrap_or(DEFAULT_HEIGHT);
    let arc = num(c, p, "arc")?.unwrap_or(0.0);
    let slant = num(c, p, "slant")?.unwrap_or(0.0);
    let location = match string(c, p, "location")? {
        Some(n) => Location::from_name(&n).ok_or_else(|| bad(c, location_names(&n)))?,
        // A curtain wall stands on a face, as it has no centre of its own to speak of.
        None if m.types.wall.get(&type_name).is_some_and(|t| t.curtain.is_some()) => Location::ExteriorFinish,
        None => Location::Centre,
    };
    let (attach_top, attach_base) = (id_opt(c, p, "attach_top")?, id_opt(c, p, "attach_base")?);
    let room_bounding = match p.get("room_bounding") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad(c, "`room_bounding` is true or false")),
    };
    // A Fixed Grid draws a wall in its pattern's lengths: each end moves to the nearest, the next wall going on from there. A
    // closed chain's last wall still closes it. A height a top level sets can't move, and its top row takes up the difference.
    let pattern = m.types.wall.get(&type_name).and_then(|t| t.curtain.as_ref());
    let height = match pattern.filter(|l| l.rows.fit == crate::curtain::Fit::Fixed && top_level.is_none()) {
        Some(l) => crate::curtain::snap_length(&l.rows, height),
        None => height,
    };
    let mut adjusted = Vec::new();
    if let Some(l) = pattern.filter(|l| l.columns.fit == crate::curtain::Fit::Fixed && arc == 0.0) {
        let closes = flag(c, p, "closed")?;
        let last = pts.len() - 1;
        for i in 1..=last {
            let (a, b) = (pts[i - 1], pts[i]);
            let given = a.dist(b);
            if given <= crate::model::TOL || (closes && i == last) {
                continue;
            }
            let length = crate::curtain::snap_length(&l.columns, given);
            if (length - given).abs() > crate::model::TOL {
                pts[i] = micron(a + (b - a).unit() * length);
                adjusted.push(json!({"wall": i - 1, "given": given, "length": length}));
            }
        }
    }
    let m = s.model_mut();
    let ids: Vec<Id> = pts
        .windows(2)
        .filter_map(|seg| match seg {
            [a, b] => Some(m.insert(Element::Wall(Wall {
                params: Default::default(),
                type_name: type_name.clone(),
                level,
                start: *a,
                end: *b,
                top_level,
                height,
                base_offset,
                top_offset,
                arc,
                location,
                attach_top,
                attach_base,
                room_bounding,
                join: true,
                curtain: None,
                panel_of: None,
                slant,
                profile: Vec::new(),
                framing_edits: Vec::new(),
                imported: None,
            }))),
            _ => None,
        })
        .collect();
    let mut out = json!({"ids": ids});
    if !adjusted.is_empty() {
        out["adjusted"] = json!(adjusted);
    }
    let malformed: Vec<Id> = crate::curtain::malformed_among(&s.model, ids.iter().copied());
    if !malformed.is_empty() {
        out["warning"] = json!(format!(
            "{} (wall {malformed:?}); `modify {{id, curtain: {{absorb_columns: true}}}}` removes the last interior grid",
            crate::curtain::MALFORMED
        ));
    }
    Ok(out)
}

pub(super) fn location_names(n: &str) -> String {
    let names: Vec<&str> = Location::ALL.iter().map(|l| l.name()).collect();
    format!("`location` is one of {}, not `{n}`", names.join(", "))
}

/// Which way `flip` turns an opening: the hand cycle, the face, or each opening's own rule.
#[derive(Clone, Copy)]
pub(super) enum Cycle {
    Hand,
    Facing,
    Auto,
}

/// `cycle`, one of `hand`, `facing` or `auto`: relative on, or each opening by what it can flip.
pub(super) fn cycle_param(c: &str, p: &Value) -> Result<Option<Cycle>, String> {
    let Some(name) = string(c, p, "cycle")? else { return Ok(None) };
    match name.trim() {
        "hand" => Ok(Some(Cycle::Hand)),
        "facing" => Ok(Some(Cycle::Facing)),
        "auto" => Ok(Some(Cycle::Auto)),
        other => Err(bad(c, format!("`cycle` is one of `hand`, `facing` or `auto`, not `{other}`"))),
    }
}

/// Why an opening can't flip `flag`, and what it can flip instead.
pub(super) fn unsupported(name: &str, id: Id, flag: &str, flips: Flips) -> String {
    let can = match flips {
        Flips { hand: true, facing: true } => "`hand` and `facing`",
        Flips { hand: false, facing: true } => "`facing`",
        Flips { hand: true, facing: false } => "`hand`",
        _ => "nothing",
    };
    format!("{name} {id} can't flip `{flag}`: it can flip {can}")
}

/// Walls turned round about their location lines: they run the other way, so their exterior sides
/// go to the other side; their doors and windows stay where they are, swinging and hinged as they were.
/// Doors and windows in `ids` are turned over as `hand`, `facing` or `cycle` say.
pub(super) fn flip(s: &mut Session, p: &Value) -> R {
    let c = "flip";
    only(c, p, &["ids", "hand", "facing", "cycle"])?;
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let hand = optional_flag(c, p, "hand")?;
    let facing = optional_flag(c, p, "facing")?;
    let cycle = cycle_param(c, p)?;
    if cycle.is_some() && (hand.is_some() || facing.is_some()) {
        return Err(bad(c, "`cycle` turns an opening by its own rule, so it takes neither `hand` nor `facing`"));
    }
    let stair = |id: &Id| matches!(m.elements.get(id), Some(Element::Stair(_) | Element::Ramp(_)));
    let walls: Vec<Id> = ids.iter().copied().filter(|id| m.wall(*id).is_some()).collect();
    let openings: Vec<Id> = ids.iter().copied().filter(|id| m.wall(*id).is_none() && !stair(id)).collect();
    if let Some(id) = openings.iter().find(|id| m.elements.get(**id).is_none_or(|e| m.opening_flips(e).is_none())) {
        let what = m.elements.get(*id).map_or("nothing", Element::category);
        return Err(bad(c, format!("{what} {id} isn't a wall, a stair, a ramp, a door or a window")));
    }
    // What each opening can turn: a flag it doesn't have is refused, and one given without `cycle` needs its own.
    let mut capable: BTreeMap<Id, Flips> = BTreeMap::new();
    for &id in &openings {
        let Some(e) = m.elements.get(id) else { continue };
        let flips = m.opening_flips(e).unwrap_or_default();
        let name = e.category();
        if cycle.is_none() && hand.is_none() && facing.is_none() {
            return Err(bad(c, format!("{name} {id}: give `hand`, `facing` or `cycle` to flip it")));
        }
        if hand.is_some() && !flips.hand {
            return Err(bad(c, unsupported(name, id, "hand", flips)));
        }
        if facing.is_some() && !flips.facing {
            return Err(bad(c, unsupported(name, id, "facing", flips)));
        }
        match cycle {
            Some(Cycle::Hand) if !flips.hand => return Err(bad(c, unsupported(name, id, "hand", flips))),
            Some(Cycle::Facing) if !flips.facing => return Err(bad(c, unsupported(name, id, "facing", flips))),
            _ => {}
        }
        capable.insert(id, flips);
    }
    if ids.is_empty() {
        return Ok(json!({"flipped": [], "states": {}}));
    }
    // A flipped wall's doors and windows turn round with it: a pinned one stops it.
    let guids: BTreeSet<Guid> = walls.iter().map(|id| m.guid(*id)).collect();
    let mut blocked = ids.clone();
    blocked.extend(hosted_openings(m, &guids));
    refuse_pinned(c, m, &blocked, "flip")?;
    // A stair climbs the other way: from where its top was, down the same runs, to where its foot was.
    let flipped: BTreeMap<Id, Stair> = ids
        .iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Stair(st)) => Some((*id, stairs::flipped(m, st)?)),
            _ => None,
        })
        .collect();
    let explicit: BTreeSet<Id> = openings.iter().copied().collect();
    let m = s.model_mut();
    for (id, st) in flipped {
        if let Some(Element::Stair(old)) = m.elements.get_mut(id) {
            *old = st;
        }
    }
    // A ramp climbs the other way along what was drawn.
    for id in &ids {
        if let Some(Element::Ramp(r)) = m.elements.get_mut(id) {
            r.flipped = !r.flipped;
        }
    }
    let lengths: BTreeMap<Guid, f64> = walls.iter().filter_map(|id| Some((m.guid(*id), Axis::of(m.wall(*id)?).length()))).collect();
    for (id, e) in m.elements.iter_mut() {
        match e {
            Element::Wall(w) if walls.contains(id) => {
                std::mem::swap(&mut w.start, &mut w.end);
                w.arc = -w.arc + 0.0;
            }
            Element::Door(o) | Element::Window(o) if lengths.contains_key(&o.host) => {
                o.offset = lengths.get(&o.host).copied().unwrap_or_default() - o.offset;
                // One listed as well takes its own flip below: the wall moves it, but doesn't turn it.
                if !explicit.contains(id) {
                    (o.flip_facing, o.flip_hand) = (!o.flip_facing, !o.flip_hand);
                }
            }
            // On a side of the flipped wall: the same face, which is now its other side, as far from its other end.
            Element::Component(cp) => {
                if let Some(Hosted { host: HostRef::Face { element, face }, uv, .. }) = &mut cp.host
                    && let Some(length) = lengths.get(element)
                {
                    uv[0] = length - uv[0];
                    *face = face.other_side();
                }
            }
            _ => {}
        }
    }
    let hosts: BTreeMap<Guid, Guid> = m
        .elements
        .with_guids()
        .filter_map(|(_, id, e)| match e {
            Element::Door(o) | Element::Window(o) => Some((id, o.host)),
            _ => None,
        })
        .collect();
    // Dimensions keep to the same lines: a flipped wall's left and right swap, and its start and end, and its doors' jambs'.
    for e in m.elements.values_mut() {
        if let Element::Dimension(d) = e {
            for r in &mut d.refs {
                // A flipped wall runs the other way, and across it in to out is out to in: an end swaps too.
                if lengths.contains_key(&r.id) {
                    r.face = r.face.flipped();
                    r.point = r.point.map(End::other);
                } else if hosts.get(&r.id).is_some_and(|h| lengths.contains_key(h)) {
                    r.face = r.face.mirrored();
                    r.point = r.point.map(End::other);
                }
            }
        }
    }
    // The listed openings turn by the rule asked for, their own where `cycle` is `auto`.
    let mut states = Map::new();
    for &id in &openings {
        let Some(Element::Door(o) | Element::Window(o)) = m.elements.get_mut(id) else { continue };
        let flips = capable.get(&id).copied().unwrap_or_default();
        match cycle {
            Some(Cycle::Auto) => {
                if flips.hand {
                    let was = o.flip_hand;
                    o.flip_hand = !was;
                    if flips.facing {
                        o.flip_facing ^= was;
                    }
                } else if flips.facing {
                    o.flip_facing = !o.flip_facing;
                }
            }
            Some(Cycle::Hand) => {
                let was = o.flip_hand;
                o.flip_hand = !was;
                o.flip_facing ^= was;
            }
            Some(Cycle::Facing) => o.flip_facing = !o.flip_facing,
            None => {
                if let Some(hand) = hand {
                    o.flip_hand = hand;
                }
                if let Some(facing) = facing {
                    o.flip_facing = facing;
                }
            }
        }
        states.insert(id.to_string(), json!({"hand": o.flip_hand, "facing": o.flip_facing}));
    }
    Ok(json!({"flipped": ids, "states": states}))
}

pub(super) fn door(s: &mut Session, p: &Value) -> R {
    opening(s, p, true)
}

pub(super) fn window(s: &mut Session, p: &Value) -> R {
    opening(s, p, false)
}

pub(super) fn opening(s: &mut Session, p: &Value, is_door: bool) -> R {
    let o = build_opening(&s.model, p, is_door)?;
    let (host, offset, mark) = (s.model.elements.id(o.host), o.offset, o.mark.clone());
    let id = s.model_mut().insert(if is_door { Element::Door(o) } else { Element::Window(o) });
    Ok(json!({"id": id, "host": host, "offset": offset, "mark": mark}))
}

/// The door or window `p` asks for, before it is in the model: what the `door` and `window` commands insert, and what
/// the desktop sketches under the cursor.
pub fn opening_of(m: &Model, p: &Value, is_door: bool) -> Result<Element, String> {
    build_opening(m, p, is_door).map(|o| if is_door { Element::Door(o) } else { Element::Window(o) })
}

pub(super) fn build_opening(m: &Model, p: &Value, is_door: bool) -> Result<Opening, String> {
    let c = if is_door { "door" } else { "window" };
    let requested_level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    let types = if is_door { &m.types.door } else { &m.types.window };
    // Of a family's type, or one of the project's own.
    let family = string(c, p, "family")?;
    let (type_name, family_sill) = match &family {
        Some(name) => {
            let kind = if is_door { crate::family::Category::Door } else { crate::family::Category::Window };
            let f = m.families.get(name).filter(|f| f.category == kind).ok_or_else(|| {
                let names: Vec<&str> = m.families.iter().filter(|(_, f)| f.category == kind).map(|(n, _)| n.as_str()).collect();
                bad(c, format!("there's no {c} family `{name}` (there are: {})", names.join(", ")))
            })?;
            let type_name = match string(c, p, "type")? {
                Some(t) => t,
                None => f.types.keys().next().cloned().ok_or_else(|| bad(c, format!("family `{name}` has no type")))?,
            };
            let values = f.values(&type_name, &BTreeMap::new()).map_err(|e| bad(c, e))?;
            let sill = match values.get(crate::family::SILL) {
                Some(crate::family::Val::Number(x)) => Some(*x),
                _ => None,
            };
            (type_name, sill)
        }
        None => (type_param(c, p, m, c)?, None),
    };
    let at = point_opt(c, p, "at")?;
    let (host, along_at) = match id_opt(c, p, "wall")? {
        Some(h) => {
            let w = m.wall(h).ok_or_else(|| bad(c, format!("{h} is not a wall")))?;
            (m.guid(h), at.map_or(w.start.dist(w.end) / 2.0, |a| along(w, a)))
        }
        None if absent(p.get("level")) => {
            let at = at.ok_or_else(|| bad(c, "give `at` [x, y] on a wall, or `wall` with `offset`"))?;
            wall_on_any_level(m, at).ok_or_else(|| opening_host_error(c, m, at, None))?
        }
        None => {
            let at = at.ok_or_else(|| bad(c, "give `at` [x, y] on a wall, or `wall` with `offset`"))?;
            let level = level_param(c, m, p, "level")?;
            wall_at(m, level, at).ok_or_else(|| opening_host_error(c, m, at, Some(level)))?
        }
    };
    let offset = num(c, p, "offset")?.unwrap_or(along_at);
    let default_sill = family_sill.unwrap_or_else(|| match &family {
        Some(_) if is_door => 0.0,
        Some(_) => 900.0,
        None => types.get(&type_name).map_or(0.0, |t| t.sill),
    });
    let sill = if is_door { 0.0 } else { num(c, p, "sill")?.unwrap_or(default_sill) };
    // Files and all geometry keep the sill relative to the host's own base. Only an explicitly requested different
    // level changes the placement datum; same-level raised walls keep their host-relative placement.
    let sill = if let Some(level) = requested_level
        && let Some(w) = m.wall(host)
        && level != w.level
    {
        m.elevation(level) + sill - m.own_base(w)
    } else {
        sill
    };
    let mark = match string(c, p, "mark")? {
        Some(mk) => mk,
        None => next_number(m.elements.values().filter_map(|e| match e {
            Element::Door(o) if is_door => Some(o.mark.as_str()),
            Element::Window(o) if !is_door => Some(o.mark.as_str()),
            _ => None,
        })),
    };
    let o = Opening {
        params: Default::default(),
        family,
        type_name,
        host,
        offset,
        sill,
        mark,
        flip_facing: flag(c, p, "flip_facing")?,
        flip_hand: flag(c, p, "flip_hand")?,
        slanted: flag(c, p, "slanted")?,
    };
    Ok(o)
}

pub(super) fn floor(s: &mut Session, p: &Value) -> R {
    let c = "floor";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "floor")?;
    let outline = match string(c, p, "outline")? {
        Some(name) => Some(WallFace::parse(&name).ok_or_else(|| {
            let names: Vec<&str> = WallFace::ALL.iter().map(|f| f.named()).collect();
            bad(c, format!("`outline` is one of {}, not `{name}`", names.join(", ")))
        })?),
        None => None,
    };
    let outline_offset = num(c, p, "outline_offset")?.unwrap_or(0.0);
    if outline.is_none() && p.get("outline_offset").is_some_and(|v| !v.is_null()) {
        return Err(bad(c, "`outline_offset` needs `outline`: say which face to offset from"));
    }
    if outline.is_some() && !absent(p.get("boundary")) {
        return Err(bad(c, "give either `boundary` or `outline`, not both"));
    }
    if outline.is_some() && !absent(p.get("sketch")) {
        return Err(bad(c, "give either `sketch` or `outline`, not both"));
    }
    let (mut boundary, openings, sketch) = match sketched(c, p, "openings", &[])? {
        Some((r, lines)) => (r.outer, r.holes, lines),
        None => {
            let (boundary, found) = match absent(p.get("boundary")) {
                true => match outline {
                    Some(face) => floor_outline_faces(m, level, face, outline_offset).map_err(|e| bad(c, e))?,
                    None => floor_outline(m, level)
                        .ok_or_else(|| bad(c, format!("no walls enclose an area on {}; give `boundary`", level_name(m, level))))?,
                },
                false => (ring(points(c, p, "boundary")?), Vec::new()),
            };
            (boundary, rings(c, p, "openings")?.unwrap_or(found), Vec::new())
        }
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let arrow = match absent(p.get("arrow")) {
        true => None,
        false => match points(c, p, "arrow")?.as_slice() {
            &[tail, head] => Some([tail, head]),
            _ => return Err(bad(c, "`arrow` is [[x, y], [x, y]]: its tail, then its head")),
        },
    };
    let (offset, slope) = (num(c, p, "offset")?.unwrap_or(0.0), num(c, p, "slope")?.unwrap_or(0.0));
    let structural = flag(c, p, "structural")?;
    // Its openings lie inside it and apart, or the model refuses it.
    let area = m2(geom::area(&boundary) - openings.iter().map(|o| geom::area(o).abs()).sum::<f64>());
    let id = s.model_mut().insert(Element::Floor(Floor {
        imported: None,
        params: Default::default(),
        type_name,
        level,
        boundary,
        openings,
        offset,
        slope,
        arrow,
        structural,
        sketch,
        shape: Default::default(),
        framing: None,
        framing_angle: None,
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
    }));
    let mut reply = json!({"id": id, "area_m2": area});
    if let Some(face) = outline {
        reply["outline"] = json!(face.named());
        reply["outline_offset"] = json!(outline_offset);
    }
    Ok(reply)
}

pub(super) fn ceiling(s: &mut Session, p: &Value) -> R {
    let c = "ceiling";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "ceiling")?;
    let drawn = sketched(c, p, "openings", &[])?;
    let sketch = drawn.as_ref().map(|(_, lines)| lines.clone()).unwrap_or_default();
    let (mut boundary, found) = match (drawn, absent(p.get("boundary")), point_opt(c, p, "point")?) {
        (Some((r, _)), ..) => (r.outer, r.holes),
        (None, false, _) => (ring(points(c, p, "boundary")?), Vec::new()),
        // The room's free floor: what the walls' faces close around the point, and the walls standing
        // inside it, clockwise as a floor's openings are.
        (None, true, Some(at)) => geom::region_at(&m.face_lines(level), at, TOL)
            .map(|r| {
                let holes = r.holes.iter().map(|h| tidy(&h.iter().rev().copied().collect::<Vec<P2>>())).collect();
                (geom::corners(&r.outer).into_iter().map(micron).collect(), holes)
            })
            .ok_or_else(|| bad(c, format!("no walls on {} close around [{}, {}]; give `boundary`", level_name(m, level), at.0, at.1)))?,
        (None, true, None) => return Err(bad(c, "`point` [x, y] in a room, `boundary` [[x, y], …] or `sketch` is required")),
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let openings: Vec<Vec<P2>> = rings(c, p, "openings")?.unwrap_or(found);
    let offset = num(c, p, "offset")?.unwrap_or(CEILING_HEIGHT);
    // Its openings lie inside it and apart, or the model refuses it.
    let area = m2(geom::area(&boundary) - openings.iter().map(|o| geom::area(o).abs()).sum::<f64>());
    let id = s.model_mut().insert(Element::Ceiling(Ceiling {
        imported: None,
        params: Default::default(),
        type_name,
        level,
        boundary,
        openings,
        offset,
        sketch,
    }));
    Ok(json!({"id": id, "area_m2": area}))
}

pub(super) fn shaft(s: &mut Session, p: &Value) -> R {
    let c = "shaft";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let (mut boundary, openings, sketch) = match sketched(c, p, "openings", &[])? {
        Some((r, lines)) => (r.outer, r.holes, lines),
        None => (ring(points(c, p, "boundary")?), rings(c, p, "openings")?.unwrap_or_default(), Vec::new()),
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let (top_level, height) = top_param(c, m, p, level)?;
    let base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
    let id = s.model_mut().insert(Element::Shaft(Shaft { level, boundary, openings, top_level, height, base_offset, sketch }));
    Ok(json!({"id": id}))
}

/// A mass's footprint area (m²), height (mm) and volume (m³).
pub(super) fn mass_size(m: &Model, ms: &Mass) -> (f64, f64, f64) {
    let (bottom, top) = m.span(ms.level, ms.base_offset, ms.top_level, ms.height);
    (m2(geom::area(&ms.boundary).abs()), top - bottom, (m.mass_volume(ms, bottom, top) / 1e7).round() / 100.0)
}

pub(super) fn mass(s: &mut Session, p: &Value) -> R {
    let c = "mass";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let mut boundary = points(c, p, "boundary")?;
    let mut top = match (absent(p.get("top")), absent(p.get("lean"))) {
        (false, false) => return Err(bad(c, "give `top`, an outline, or `lean`, how far the top moves sideways, not both")),
        (false, true) => Some(points(c, p, "top")?),
        (true, false) => {
            let by = point_req(c, p, "lean")?;
            Some(boundary.iter().map(|q| *q + by).collect::<Vec<P2>>())
        }
        (true, true) => None,
    };
    // Counter-clockwise, and its top outline the same way round, twin for twin.
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
        if let Some(t) = top.as_mut() {
            t.reverse();
        }
    }
    let (top_level, height) = top_param(c, m, p, level)?;
    let name = string(c, p, "name")?.unwrap_or_else(|| m.language.word("Mass").into());
    let ms = Mass {
        name,
        level,
        top: top.filter(|t| *t != boundary),
        boundary,
        top_level,
        height,
        base_offset: num(c, p, "base_offset")?.unwrap_or(0.0),
        params: Default::default(),
    };
    let (area, height, volume) = mass_size(m, &ms);
    let id = s.model_mut().insert(Element::Mass(ms));
    Ok(json!({"id": id, "area_m2": area, "height": height, "volume_m3": volume}))
}

/// The mass `mass` names.
pub(super) fn mass_of(c: &str, m: &Model, p: &Value) -> Result<(Id, Mass), String> {
    let mass = id_opt(c, p, "mass")?.ok_or_else(|| bad(c, "`mass`, the id of a mass, is required"))?;
    match (m.elements.id(mass), m.elements.get(mass)) {
        (Some(id), Some(Element::Mass(ms))) => Ok((id, ms.clone())),
        _ => Err(bad(c, format!("{mass} isn't a mass"))),
    }
}

/// The elements `made` (an id, or a list of them) holding `value` under `key`: their ids.
pub(super) fn mark(s: &mut Session, made: &Value, key: &str, value: Value) -> Vec<Id> {
    let ids: Vec<Id> =
        made.as_array().map_or_else(|| made.as_u64().into_iter().collect(), |a| a.iter().filter_map(Value::as_u64).collect());
    for id in &ids {
        if let Some(params) = s.model_mut().elements.get_mut(id).and_then(Element::params_mut) {
            params.insert(key.into(), value.clone());
        }
    }
    ids
}

/// `p` with the parameters of `from` that `keys` name, for the command that makes the element.
pub(super) fn passing(p: &Value, keys: &[&str], mut to: Value) -> Value {
    for k in keys.iter().filter(|k| !absent(p.get(**k))) {
        to[*k] = p[*k].clone();
    }
    to
}

pub(super) fn mass_floors(s: &mut Session, p: &Value) -> R {
    let c = "mass_floors";
    let m = &s.model;
    let masses: Vec<(Id, Mass)> = match id_opt(c, p, "mass")? {
        Some(_) => vec![mass_of(c, m, p)?],
        None => m.elements.iter().filter_map(|(id, e)| if let Element::Mass(ms) = e { Some((*id, ms.clone())) } else { None }).collect(),
    };
    if masses.is_empty() {
        return Err(bad(c, "no mass; make one with `mass`"));
    }
    let prune = flag(c, p, "prune")?;
    let kind = string(c, p, "type")?;
    let (mut ids, mut made, mut updated, mut stale, mut removed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (mass, ms) in &masses {
        let held = massing::floors_of(&s.model, s.model.guid(*mass));
        let slices = s.model.mass_slices(ms);
        let levels: Vec<Id> = slices.iter().map(|(level, _, _)| *level).collect();
        for &(level, z, _) in &slices {
            // The outline of the mass at the level: its footprint, or between that and its top outline if it's lofted.
            let ring = s.model.mass_outline(ms, z);
            let Some(&(f, _)) = held.iter().find(|(_, l)| s.model.same(*l, level)) else {
                let made_one = floor(s, &passing(p, &["type"], json!({"boundary": ring, "level": level})))?;
                for id in mark(s, &made_one["id"], massing::FLOOR, json!({"mass": mass, "level": level})) {
                    made.push(id);
                    ids.push(id);
                }
                continue;
            };
            ids.push(f);
            // A floor that already has the outline (and the type) is left alone, so a second run is no undo step.
            if let Some(Element::Floor(fl)) = s.model.elements.get(f)
                && (fl.boundary != ring || kind.as_ref().is_some_and(|k| *k != fl.type_name))
                && let Some(Element::Floor(fl)) = s.model_mut().elements.get_mut(f)
            {
                fl.boundary = ring;
                fl.type_name = kind.clone().unwrap_or_else(|| fl.type_name.clone());
                updated.push(f);
            }
        }
        let levels: Vec<Guid> = levels.into_iter().map(|l| s.model.guid(l)).collect();
        for (f, _) in held.into_iter().filter(|(_, l)| !levels.contains(l)) {
            if prune { removed.push(f) } else { stale.push(f) }
        }
    }
    if !removed.is_empty() {
        delete_elements(s, &removed)?;
    }
    Ok(json!({"ids": ids, "made": made, "updated": updated, "stale": stale, "removed": removed}))
}

pub(super) fn show_mass(s: &mut Session, p: &Value) -> R {
    let c = "show_mass";
    let want = match p.get("show") {
        v if absent(v) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(v) => return Err(bad(c, format!("`show` must be true or false, got {v}"))),
        None => None,
    };
    let view = passing(p, &["view"], json!({}));
    let hidden = |r: &Value| r["hidden"].as_array().is_some_and(|h| h.iter().any(|n| n == "mass"));
    let show = want.unwrap_or_else(|| view_graphics(s, &view).is_ok_and(|r| hidden(&r)));
    let mut q = view;
    q[if show { "show" } else { "hide" }] = json!(["mass"]);
    let r = view_graphics(s, &q).map_err(|e| e.replacen("graphics", c, 1))?;
    Ok(json!({"shown": !hidden(&r), "hidden": r["hidden"], "view": r["view"], "name": r["name"]}))
}

pub(super) fn wall_by_face(s: &mut Session, p: &Value) -> R {
    let c = "wall_by_face";
    let (mass, ms) = mass_of(c, &s.model, p)?;
    let (ring, crown) = (ms.footprint(), ms.top_ring());
    let n = ring.len();
    // A wall stands plumb, so only on a face whose top edge is right over its bottom edge.
    let faces: BTreeSet<usize> = match p.get("faces") {
        v if absent(v) => {
            let faces: BTreeSet<usize> = (0..n).filter(|f| massing::plumb(&ring, &crown, *f)).collect();
            if faces.is_empty() {
                return Err(bad(c, "every face of the mass leans, and a wall stands plumb; none can stand on one"));
            }
            faces
        }
        Some(Value::Array(a)) if a.len() <= MAX_POINTS => a
            .iter()
            .map(|v| {
                let face = v.as_u64().and_then(|f| usize::try_from(f).ok()).filter(|f| *f < n).ok_or_else(|| {
                    bad(c, format!("face {v} isn't an edge of the footprint: 0 to {}, from its first point", n.saturating_sub(1)))
                })?;
                if massing::plumb(&ring, &crown, face) {
                    Ok(face)
                } else {
                    Err(bad(c, format!("face {face} leans, and a wall stands plumb")))
                }
            })
            .collect::<Result<_, _>>()?,
        Some(v) => return Err(bad(c, format!("`faces` must be a list of edge numbers, got {v}"))),
        None => (0..n).collect(),
    };
    let top = ms.top_level.map_or_else(|| json!({"height": ms.height}), |t| json!({"top_level": t}));
    let mut ids = Vec::new();
    for f in faces {
        // Counter-clockwise, the mass is to the left of its edge; a wall faces out to its left, so it runs the other way.
        let (a, b) = (ring[f], ring[(f + 1) % n]);
        let mut q = json!({"points": [b, a], "level": ms.level, "base_offset": ms.base_offset, "location": "exterior-finish"});
        q.as_object_mut().into_iter().for_each(|o| o.extend(top.as_object().cloned().unwrap_or_default()));
        let made = wall(s, &passing(p, &["type", "location"], q))?;
        ids.extend(mark(s, &made["ids"], massing::FACE, json!({"mass": mass, "face": f})).into_iter().map(Value::from));
    }
    Ok(json!({"ids": ids}))
}

/// The curtain wall a command names under `wall`.
pub(super) fn curtain_host(c: &str, m: &Model, p: &Value) -> Result<Id, String> {
    let v = p.get("wall").ok_or_else(|| bad(c, "`wall` is required: a curtain wall's id"))?;
    let id = element_id(c, m, v)?;
    if m.wall(id).and_then(|w| crate::curtain::pattern(m, w)).is_none() {
        return Err(bad(c, format!("{id} isn't a curtain wall")));
    }
    Ok(id)
}

/// A whole number the command needs.
pub(super) fn whole(c: &str, p: &Value, key: &str) -> Result<i64, String> {
    p.get(key).and_then(Value::as_i64).ok_or_else(|| bad(c, format!("`{key}` is a whole number, as `curtain_parts` lists")))
}

/// The places a `curtain_part` names: its `parts`, or the one its `part`, `column` and `row` say.
pub(super) fn part_places(c: &str, p: &Value) -> Result<Vec<crate::curtain::Address>, String> {
    const MAX_PLACES: usize = 100_000;
    let one = |x: &Value| {
        let part = string(c, x, "part")?.ok_or_else(|| bad(c, "`part` is required: panel, vertical, horizontal or corner"))?;
        crate::curtain::address(&part, whole(c, x, "column")?, whole(c, x, "row")?)
            .ok_or_else(|| bad(c, format!("`part` is panel, vertical, horizontal or corner, not `{part}`")))
    };
    match p.get("parts") {
        None => Ok(vec![one(p)?]),
        Some(Value::Array(list)) if !list.is_empty() && list.len() <= MAX_PLACES => list.iter().map(one).collect(),
        Some(v) => Err(bad(c, format!("`parts` is a list of up to {MAX_PLACES} {{part, column, row}}, got {v}"))),
    }
}

pub(super) fn curtain_part(s: &mut Session, p: &Value) -> R {
    use crate::curtain::Address;
    let c = "curtain_part";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let places = part_places(c, p)?;
    let reset = flag(c, p, "reset")?;
    let given = match p.get("type") {
        _ if reset => None,
        None => return Err(bad(c, "`type` (a name, or null for none) or `reset: true` is required")),
        Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.clone()),
        Some(v) => return Err(bad(c, format!("`type` is a name or null, got {v}"))),
    };
    let host = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, host);
    let has = laid.finder();
    for at in &places {
        if let Some(n) = &given {
            let (known, family) = match at {
                Address::Cell { .. } => (m.types.curtain_panel.contains_key(n), "curtain panel"),
                Address::Corner { .. } => (m.types.corner_mullion.contains_key(n), "corner mullion"),
                _ => (m.types.mullion.contains_key(n), "mullion"),
            };
            if !known {
                return Err(bad(c, format!("`{n}` isn't a {family} type")));
            }
        }
        if !reset && !has(*at) {
            return Err(bad(c, format!("no such part on wall {id} at {at:?}; `curtain_parts` lists them")));
        }
    }
    let model = s.model_mut();
    let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let mut edits = w.curtain.take().unwrap_or_default();
    // The places by address, so each costs a lookup, not a pass over the wall's edits.
    let wanted: std::collections::HashSet<Address> = places.iter().copied().collect();
    if reset {
        edits.parts.retain(|e| !wanted.contains(&e.at));
    } else {
        let mut edited = std::collections::HashSet::new();
        for e in edits.parts.iter_mut().filter(|e| wanted.contains(&e.at)) {
            e.type_name = given.clone();
            edited.insert(e.at);
        }
        for at in places.iter().filter(|at| edited.insert(**at)) {
            edits.parts.push(crate::curtain::PartEdit { at: *at, type_name: given.clone(), ..Default::default() });
        }
    }
    w.curtain = (edits != Default::default()).then_some(edits);
    // It has its id and GUID at once, to answer with.
    model.sync_library();
    let Some(Element::Wall(w)) = model.elements.get(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let edit = w.curtain.iter().flat_map(|e| &e.parts).find(|e| places.first() == Some(&e.at));
    Ok(json!({"wall": id, "id": edit.map(|e| e.id), "guid": edit.map(|e| e.guid)}))
}

pub(super) fn curtain_grid(s: &mut Session, p: &Value) -> R {
    use crate::curtain::{Grid, GridWay, MANUAL_LINE};
    let c = "curtain_grid";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let way = match string(c, p, "way")?.as_deref() {
        Some("vertical") => GridWay::Vertical,
        Some("horizontal") => GridWay::Horizontal,
        other => return Err(bad(c, format!("`way` is vertical or horizontal, not {other:?}"))),
    };
    let w = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, w);
    let spans = if way == GridWay::Vertical { &laid.columns } else { &laid.rows };
    let line = match p.get("line") {
        None | Some(Value::Null) => None,
        Some(_) => Some(whole(c, p, "line")?),
    };
    if let Some(l) = line
        && !spans.iter().skip(1).any(|x| x.index == l)
    {
        return Err(bad(c, format!("no grid line {l} that way on wall {id}; `curtain_parts` lists its `grids`")));
    }
    let is_mine = |g: &&Grid, l: i64| g.way == way && MANUAL_LINE.saturating_add(g.number) == l;
    let grids = w.curtain.as_ref().map_or(&[][..], |e| &e.grids[..]);
    let reset = flag(c, p, "reset")?;
    if reset {
        let l = line.ok_or_else(|| bad(c, "`reset` needs the `line` to take off"))?;
        let Some(g) = grids.iter().find(|g| is_mine(g, l)).cloned() else {
            return Err(bad(c, format!("grid line {l} is the pattern's own: change the pattern, or move it to make it manual")));
        };
        let number = g.number;
        let model = s.model_mut();
        let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
        let mut e = w.curtain.take().unwrap_or_default();
        e.grids.retain(|x| !(x.way == way && x.number == number));
        if g.moved.is_none() {
            e.removed.retain(|a| match (*a, way) {
                (crate::curtain::Address::Vertical { column, .. }, GridWay::Vertical) => column != l,
                (crate::curtain::Address::Horizontal { row, .. }, GridWay::Horizontal) => row != l,
                _ => true,
            });
        }
        if let Some(back) = g.moved {
            e.renamed(way, l, back);
            rename_panel_walls(model, id, way, l, back);
        }
        let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
        w.curtain = (e != Default::default()).then_some(e);
        return Ok(json!({"wall": id, "line": back_line(g.moved), "manual": false}));
    }
    let at = num(c, p, "at")?.ok_or_else(|| bad(c, "`at` is required: mm along the wall from its start, or up from its base"))?;
    let (from, to) = (spans.first().map_or(0.0, |x| x.from), spans.last().map_or(0.0, |x| x.to));
    if !(at.is_finite() && at > from && at < to) {
        return Err(bad(c, format!("`at` {at} mm isn't along the wall: it is between {from} and {to} mm")));
    }
    let keep_clear = crate::curtain::pattern(m, w).map_or(crate::curtain::MIN_PANEL, |l| l.min_panel);
    let ends = at - from <= keep_clear || to - at <= keep_clear;
    if ends || laid.line_near(way, at, keep_clear, line) {
        return Err(bad(c, format!("`at` {at} mm is too close to another grid line: leave more than {keep_clear} mm for a panel")));
    }
    let mine = line.and_then(|l| grids.iter().find(|g| is_mine(g, l)).cloned());
    let number = match &mine {
        Some(g) => g.number,
        None => grids.iter().filter(|g| g.way == way).map(|g| g.number + 1).max().unwrap_or(0),
    };
    let new_line = MANUAL_LINE.saturating_add(number);
    let seg = line.filter(|_| mine.is_none()).and_then(|l| spans.iter().find(|x| x.index == l)).map(|x| x.seg);
    let moved = line.filter(|_| mine.is_none());
    let model = s.model_mut();
    let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let mut e = w.curtain.take().unwrap_or_default();
    if let Some(g) = e.grids.iter_mut().find(|g| g.way == way && g.number == number && mine.is_some()) {
        g.at = at;
    } else {
        e.grids.push(Grid { way, at, number, moved, seg, ..Default::default() });
        if let Some(old) = moved {
            e.renamed(way, old, new_line);
        }
    }
    w.curtain = Some(e);
    if let Some(old) = moved {
        rename_panel_walls(model, id, way, old, new_line);
    }
    model.sync_library();
    let Some(Element::Wall(w)) = model.elements.get(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let g = w.curtain.iter().flat_map(|e| &e.grids).find(|g| g.way == way && g.number == number);
    Ok(json!({"wall": id, "line": new_line, "at": at, "manual": true, "id": g.map(|g| g.id), "guid": g.map(|g| g.guid)}))
}

/// Revit's Add/Remove Segments: the segments of a wall's grid lines taken off, or put back.
pub(super) fn curtain_segment(s: &mut Session, p: &Value) -> R {
    let c = "curtain_segment";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let given = part_places(c, p)?;
    let restore = flag(c, p, "restore")?;
    let w = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, w);
    let (held, walled) = w.curtain.as_ref().map_or((&[][..], &[][..]), |e| (&e.removed[..], &e.walled[..]));
    let removed = crate::curtain::segments_after(&laid, held, &given, restore, walled).map_err(|e| bad(c, e))?;
    let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let mut e = w.curtain.take().unwrap_or_default();
    e.removed = removed;
    let answer = json!({"wall": id, "removed": e.removed});
    w.curtain = (e != Default::default()).then_some(e);
    Ok(answer)
}

/// What a grid taken off answers with: the pattern's line it went back to, if any.
pub(super) fn back_line(moved: Option<i64>) -> Value {
    moved.map_or(Value::Null, |l| json!(l))
}

/// The walls standing in curtain wall `id`'s cells, those on column or row `from` of `way` now on `to`.
pub(super) fn rename_panel_walls(m: &mut Model, id: Id, way: crate::curtain::GridWay, from: i64, to: i64) {
    let host = m.guid(id);
    let held: Vec<Id> = m
        .elements
        .iter()
        .filter_map(|(x, e)| match e {
            Element::Wall(o) if o.panel_of.is_some_and(|q| q.host == host) => Some(*x),
            _ => None,
        })
        .collect();
    for x in held {
        if let Some(Element::Wall(o)) = m.elements.get_mut(x)
            && let Some(q) = &mut o.panel_of
        {
            let index = if way == crate::curtain::GridWay::Vertical { &mut q.column } else { &mut q.row };
            if *index == from {
                *index = to;
            }
        }
    }
}

pub(super) fn curtain_parts(s: &mut Session, p: &Value) -> R {
    let c = "curtain_parts";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let w = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, w);
    let parts: Vec<Value> = laid
        .parts
        .iter()
        .filter_map(|x| {
            let shape = laid.shapes.get(x.shape as usize)?;
            let mut v = serde_json::to_value(x.address).ok()?;
            v["type"] = json!(shape.type_name);
            v["size"] = json!(shape.size);
            v["centre"] = json!(x.centre);
            if x.turn != 0.0 {
                v["turn"] = json!(x.turn.to_degrees());
            }
            Some(v)
        })
        .collect();
    let has = laid.finder();
    let edits: Vec<Value> = w
        .curtain
        .iter()
        .flat_map(|e| &e.parts)
        .filter_map(|e| {
            let mut v = serde_json::to_value(e.at).ok()?;
            v["id"] = json!(e.id);
            v["guid"] = json!(e.guid);
            v["type"] = json!(e.type_name);
            v["on_wall"] = json!(has(e.at));
            Some(v)
        })
        .collect();
    let guid = m.guid(id);
    let walls: Vec<Value> = m
        .elements
        .iter()
        .filter_map(|(x, e)| match e {
            Element::Wall(o) => o.panel_of.filter(|q| q.host == guid).map(|q| json!({"id": x, "column": q.column, "row": q.row})),
            _ => None,
        })
        .collect();
    let grid = |way: &str, spans: &[crate::curtain::Span]| -> Vec<Value> {
        let kind = |x: &crate::curtain::Span| if x.manual { "manual" } else { "auto" };
        spans.iter().skip(1).map(|x| json!({"way": way, "line": x.index, "at": x.from, "kind": kind(x)})).collect()
    };
    let mut grids = grid("vertical", &laid.columns);
    grids.extend(grid("horizontal", &laid.rows));
    let removed = w.curtain.as_ref().map_or(&[][..], |e| &e.removed[..]);
    Ok(json!({"wall": id, "parts": parts, "grids": grids, "edits": edits, "walls": walls, "removed": removed}))
}
