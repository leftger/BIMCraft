#[allow(unused_imports)]
use super::*;

#[cfg(test)]
pub(super) fn delete_from_scratch(s: &mut Session, p: &Value) -> R {
    let c = "delete";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    deletable(c, m, &ids)?;
    let mut gone: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    // What hangs on what goes, goes: a wall's doors and windows, and their tags.
    loop {
        let hosted: Vec<Guid> = m
            .elements
            .with_guids()
            .filter(|(_, id, e)| {
                !gone.contains(id)
                    && match e {
                        Element::Door(o) | Element::Window(o) => gone.contains(&o.host),
                        Element::Wall(w) => w.panel_of.is_some_and(|q| gone.contains(&q.host)),
                        Element::Railing(r) => r.host.is_some_and(|h| gone.contains(&h)),
                        Element::Rebar(rb) => rb.host.is_some_and(|h| gone.contains(&h)),
                        Element::Component(cp) => cp.host.is_some_and(|h| gone.contains(&h.host.guid())),
                        // A circuit hangs on its board.
                        Element::Circuit(x) => gone.contains(&x.panel),
                        // A panel schedule hangs on its board, as its viewports hang on it.
                        Element::PanelSchedule(v) => gone.contains(&v.panel),
                        // A reinforced member's detail hangs on it.
                        Element::RebarDetail(v) => gone.contains(&v.host),
                        // A framing member hangs on its system and its host; a system on its host.
                        Element::FramingMember(mb) => {
                            mb.host.is_some_and(|h| gone.contains(&h)) || mb.system.is_some_and(|s| gone.contains(&s))
                        }
                        Element::FramingSystem(sys) => sys.host.is_some_and(|h| gone.contains(&h)),
                        // A plan view goes with its level and its parent; what is annotated in a view goes with it.
                        Element::PlanView(v) => gone.contains(&v.level) || v.parent.is_some_and(|p| gone.contains(&p)),
                        // A detail goes with its parent.
                        Element::DetailView(v) => gone.contains(&v.parent),
                        Element::Tag(t) => gone.contains(&t.host) || t.view.is_some_and(|v| gone.contains(&v)),
                        Element::Dimension(d) => d.view.is_some_and(|v| gone.contains(&v)),
                        Element::Dimension3D(d) => gone.contains(&d.view),
                        Element::Viewport(v) => gone.contains(&v.sheet) || gone.contains(&v.view),
                        // Notes and spot elevations go with their view, spots with what they read.
                        Element::Text(n) => gone.contains(&n.view),
                        Element::Annotation(a) => gone.contains(&a.view),
                        Element::NorthArrow(n) => gone.contains(&n.view),
                        Element::DetailLine(l) => gone.contains(&l.view),
                        Element::FilledRegion(r) => gone.contains(&r.view),
                        Element::DetailGroup(g) => gone.contains(&g.view),
                        Element::RepeatingDetail(r) => gone.contains(&r.view),
                        Element::Spot(sp) => gone.contains(&sp.view) || sp.host.is_some_and(|h| gone.contains(&h)),
                        // An import in one view only goes with it.
                        Element::CadImport(ci) => ci.view.is_some_and(|v| gone.contains(&v)),
                        _ => false,
                    }
            })
            .map(|(_, id, _)| id)
            .collect();
        if hosted.is_empty() {
            break;
        }
        gone.extend(hosted);
    }
    // A dimension loses the references that go; left with fewer than two, it goes too.
    let mut kept = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        if let Element::Dimension(d) = e
            && !gone.contains(&guid)
            && d.refs.iter().any(|r| gone.contains(&r.target()))
        {
            let mut d = d.clone();
            d.refs.retain(|r| !gone.contains(&r.target()));
            if d.refs.len() < 2 {
                gone.insert(guid);
            } else {
                kept.push((id, d));
            }
        }
    }
    let pinned: Vec<Id> = gone.iter().filter(|g| m.pinned.contains(*g)).filter_map(|g| m.elements.id(*g)).collect();
    refuse_pinned(c, m, &pinned, "delete")?;
    // A circuit loses the devices that go, and stays, a spare, when none is left.
    let mut emptied = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        if let Element::Circuit(x) = e
            && !gone.contains(&guid)
            && x.devices.iter().any(|d| gone.contains(d))
        {
            let mut x = x.clone();
            x.devices.retain(|d| !gone.contains(d));
            emptied.push((id, x));
        }
    }
    // A board that was supplied by one that goes is left without a supply, with the rest of its data.
    let mut unfed = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        if let Element::Component(c) = e
            && !gone.contains(&guid)
            && c.panel.as_ref().and_then(|p| p.supply_from).is_some_and(|up| gone.contains(&up))
        {
            let mut c = c.clone();
            if let Some(p) = &mut c.panel {
                p.supply_from = None;
            }
            unfed.push((id, c));
        }
    }
    let deleted: Vec<Id> = m.elements.with_guids().filter(|(_, g, _)| gone.contains(g)).map(|(id, ..)| id).collect();
    let removed_systems: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingSystem(_)))).collect();
    let removed_members: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingMember(_)))).collect();
    // A plan whose view range is measured from a level that goes is measured from its own level, at the height it was.
    let rebased = crate::view_range::rebased(&s.model, &gone);
    let m = s.model_mut();
    m.pinned.retain(|g| !gone.contains(g));
    // A 3D view whose work plane's level goes sketches on the lowest level again.
    for e in m.elements.values_mut() {
        if let Element::View3D(v) = e
            && v.work_plane.as_ref().is_some_and(|wp| wp.level.is_some_and(|l| gone.contains(&l)))
        {
            v.work_plane = None;
        }
    }
    for id in &gone {
        m.elements.remove(id);
    }
    for (id, c) in unfed {
        m.elements.insert(id, Element::Component(c));
    }
    for (id, x) in emptied {
        m.elements.insert(id, Element::Circuit(x));
    }
    // What was made from a mass that goes is ordinary from then on.
    massing::forget_from_scratch(m, &gone);
    // No view keeps an override for what isn't there.
    for g in m.elements.values_mut().filter_map(graphics::graphics_mut) {
        g.elements.retain(|id, _| !gone.contains(id));
        g.linework.retain(|l| !gone.contains(&l.element));
    }
    for slot in m.elements.values_mut().filter_map(crate::underlay::slot) {
        if slot.as_ref().is_some_and(|u| gone.contains(&u.view)) {
            *slot = None;
        }
    }
    for (id, r) in rebased {
        if let Some(slot) = m.elements.get_mut(id).and_then(crate::view_range::of_mut) {
            *slot = r;
        }
    }
    for (id, d) in kept {
        m.elements.insert(id, Element::Dimension(d));
    }
    // Walls attached to a roof or a floor that goes come loose, and roofs running into one end nowhere.
    for e in m.elements.values_mut() {
        let ties = match e {
            Element::Wall(w) => vec![&mut w.attach_top, &mut w.attach_base],
            Element::Column(col) | Element::StructuralColumn(col) => vec![&mut col.attach_top, &mut col.attach_base],
            Element::Roof(r) => vec![&mut r.join],
            Element::Railing(r) => {
                r.hosts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            _ => Vec::new(),
        };
        for at in ties {
            if at.is_some_and(|a| gone.contains(&a)) {
                *at = None;
            }
        }
    }
    // A system loses the members that go; a member gone directly leaves its system.
    for e in m.elements.values_mut() {
        if let Element::FramingSystem(sys) = e {
            sys.members.retain(|g| !gone.contains(g));
        }
    }
    Ok(json!({"deleted": deleted, "removed_systems": removed_systems, "removed_members": removed_members}))
}

// ---------- reading ----------

/// Why a built-in standard refuses a change, and what the person can do instead.
pub(super) fn standard_lock(m: &Model, what: &str) -> String {
    let std = m.standard();
    format!(
        "the project follows the built-in standard `{}`: its {what} are read-only. Make your own copy: `custom_standard {{name: \"{} — office\", like: \"{}\", from_project: true, set: true}}`",
        std.short_name(),
        std.short_name(),
        std.code()
    )
}

/// Why a built-in standard refuses a change to the annotation types it owns.
pub(super) fn standard_types_lock(m: &Model) -> String {
    format!(
        "the built-in standard `{}` is read-only: it owns its level heads, spot elevations, section and elevation types and text \
         types; change them in your own copy of the standard",
        m.standard().short_name()
    )
}

/// A type of the project's that would be replaced by one of `definition`'s of the same name, if any: only the kinds the
/// command writes (`annotation` for every type, `dimension` for the adopted level/spot/section/elevation types).
pub(super) fn standard_conflicts(
    m: &Model,
    definition: &crate::standards::StandardDefinition,
    annotation: bool,
    dimension: bool,
) -> Option<String> {
    let levels = annotation || dimension;
    let text = annotation;
    if !levels && !text {
        return None;
    }
    if let Some(name) = definition.level_heads.keys().find(|n| m.level_types.get(*n).is_some_and(|t| *t != definition.level_heads[*n])) {
        return Some(name.clone());
    }
    if let Some(name) =
        definition.spot_elevations.keys().find(|n| m.spot_elevation_types.get(*n).is_some_and(|t| *t != definition.spot_elevations[*n]))
    {
        return Some(name.clone());
    }
    if let Some(name) =
        definition.section_types.keys().find(|n| m.section_types.get(*n).is_some_and(|t| *t != definition.section_types[*n]))
    {
        return Some(name.clone());
    }
    if let Some(name) =
        definition.elevation_types.keys().find(|n| m.elevation_types.get(*n).is_some_and(|t| *t != definition.elevation_types[*n]))
    {
        return Some(name.clone());
    }
    if let Some(name) = definition.text_types.keys().find(|n| m.text_types.get(*n).is_some_and(|t| *t != definition.text_types[*n])) {
        return Some(name.clone());
    }
    None
}

/// Why adopting the standard's annotation types refuses a change to a type.
pub(super) fn adopted_type_lock(m: &Model, what: &str, wanted: &str) -> String {
    format!(
        "the project adopts the {what} of the technical standard `{}` (`{wanted}`): a {what} can't be changed while Adopt Dimensions & \
         Annotations is on. Change the standard (`custom_standard` for one of the project's), or turn it off: \
         `standard {{\"adopt_dimension_types\": false}}`",
        m.standard().short_name()
    )
}

pub(super) fn standard(s: &mut Session, p: &Value) -> R {
    use crate::standards::{StandardRef, TechnicalStandard};
    let c = "standard";
    only(
        c,
        p,
        &[
            "set",
            "adapt_all",
            "adapt_line_weights",
            "adapt_object_styles",
            "adapt_units",
            "adapt_annotation_types",
            "adopt_dimension_types",
            "overwrite",
        ],
    )?;
    if let Some(name) = string(c, p, "set")? {
        let reference = match TechnicalStandard::from_code(&name) {
            Some(std) => StandardRef::Builtin(std),
            None if s.model.standards.contains_key(&name) => StandardRef::Custom(name.clone()),
            None => {
                return Err(bad(
                    c,
                    format!("`set` is nbr, iso, ansi, eu, jis, ua or the name of a standard of the project's, not `{name}`"),
                ));
            }
        };
        let definition = match &reference {
            StandardRef::Builtin(std) => std.definition().clone(),
            StandardRef::Custom(name) => match s.model.standards.get(name) {
                Some(definition) => definition.clone(),
                None => return Err(bad(c, format!("there's no technical standard `{name}` of the project's"))),
            },
        };
        let flag = |key: &str, default: bool| -> Result<bool, String> {
            match p.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(Value::Bool(b)) => Ok(*b),
                Some(v) => Err(bad(c, format!("`{key}` is true or false, not {v}"))),
            }
        };
        let adapt_all = flag("adapt_all", true)?;
        let (lw, os, un) =
            (flag("adapt_line_weights", adapt_all)?, flag("adapt_object_styles", adapt_all)?, flag("adapt_units", adapt_all)?);
        let annotation = flag("adapt_annotation_types", adapt_all)?;
        // Adopting the standard's dimension type is a project setting that outlives the command; it keeps its state unless
        // the command says otherwise, so an older `standard {set}` still changes no dimension.
        let dimensions = flag("adopt_dimension_types", s.model.adopt_dimension_types)?;
        // A type of the project's with the same name is never silently written over: the person changes or renames it first,
        // or says `overwrite: true`.
        // Only a built-in standard's own types are protected: a project's own standard is the project's to re-apply.
        if matches!(reference, StandardRef::Builtin(_))
            && !flag("overwrite", false)?
            && let Some(conflict) = standard_conflicts(&s.model, &definition, annotation, dimensions)
        {
            return Err(bad(
                c,
                format!(
                    "the project already has a type `{conflict}` that differs from the standard's; rename it or change it first, \
                     then apply the standard (or give `overwrite: true`)"
                ),
            ));
        }
        s.model_mut().apply_standard(reference, lw, os, un, annotation, dimensions);
    }
    let m = &s.model;
    let definition = m.standard_definition();
    let differs = m.standard_differs();
    let custom = matches!(m.standard, Some(StandardRef::Custom(_)));
    Ok(json!({
        "standard": m.standard_code().unwrap_or("iso"),
        "name": definition.name,
        "custom": custom,
        "based_on": serde_json::to_value(&definition.base).ok().unwrap_or(Value::Null),
        "locked": m.standard_locked(),
        "adopt_dimension_types": m.adopt_dimension_types,
        "dimension_type": definition.standard_dimension().0,
        "level_type": definition.adopted_level_head().map(|(name, _)| name.clone()),
        "spot_type": definition.adopted_spot_elevation().map(|(name, _)| name.clone()),
        "section_type": definition.adopted_section_type().map(|(name, _)| name.clone()),
        "elevation_type": definition.adopted_elevation_type().map(|(name, _)| name.clone()),
        "text_type": definition.adopted_text_type().map(|(name, _)| name.clone()),
        "families": definition.annotation_families.keys().cloned().collect::<Vec<_>>(),
        "title_block": definition.adopted_title_block().map(|(name, block)| json!({
            "name": name, "width": block.width, "height": block.height
        })),
        "owned": {
            "level": definition.level_heads.keys().cloned().collect::<Vec<_>>(),
            "spot": definition.spot_elevations.keys().cloned().collect::<Vec<_>>(),
            "section": definition.section_types.keys().cloned().collect::<Vec<_>>(),
            "elevation": definition.elevation_types.keys().cloned().collect::<Vec<_>>(),
            "text": definition.text_types.keys().cloned().collect::<Vec<_>>(),
        },
        "differs": {
            "line_weights": differs.line_weights,
            "object_styles": differs.object_styles,
            "annotation_types": differs.annotation_types,
            "section_types": differs.section_types,
            "elevation_types": differs.elevation_types,
            "text_types": differs.text_types,
            "annotation_families": differs.annotation_families,
        },
        "short_name": m.standard().short_name(),
        "region": definition.region,
        "governing_body": definition.governing_body,
        "description": definition.description,
        "references": definition.references,
        "projection": definition.projection.name(),
        "default_units": definition.default_units.name(),
        "default_sheet_size": m.standard().default_sheet_size(),
        "all": TechnicalStandard::ALL.iter().map(|s| json!({
            "code": s.code(),
            "name": s.name(),
            "short_name": s.short_name(),
            "region": s.region(),
            "description": s.description(),
            "references": s.reference_standards(),
            "custom": false,
        })).chain(m.standards.iter().map(|(name, d)| json!({
            "code": name,
            "name": d.name,
            "short_name": d.name,
            "region": d.region,
            "description": d.description,
            "references": d.references,
            "custom": true,
            "based_on": serde_json::to_value(&d.base).ok().unwrap_or(Value::Null),
        }))).collect::<Vec<_>>()
    }))
}

pub(super) fn custom_standard(s: &mut Session, p: &Value) -> R {
    use crate::standards::{StandardBase, StandardRef, TechnicalStandard};
    let c = "custom_standard";
    let fields = [
        "base",
        "region",
        "governing_body",
        "references",
        "description",
        "projection",
        "default_units",
        "sheets",
        "line_weights",
        "object_styles",
        "dimension_style",
        "dimension_type_name",
        "dimension_type",
        "level_type_name",
        "spot_type_name",
        "level_heads",
        "spot_elevations",
        "section_types",
        "elevation_types",
        "section_type_name",
        "elevation_type_name",
        "text_types",
        "text_type_name",
        "annotation_families",
        "title_block_name",
        "title_block",
    ];
    let control = ["name", "like", "from_project", "set", "rename", "delete"];
    only(c, p, &[&control[..], &fields[..]].concat())?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        return Ok(json!({
            "standards": m.standards.iter().map(|(name, d)| json!({
                "name": name,
                "base": serde_json::to_value(&d.base).ok().unwrap_or(Value::Null),
                "region": d.region,
                "description": d.description,
                "custom": true,
            })).collect::<Vec<_>>(),
            "builtins": TechnicalStandard::ALL.iter().map(|std| json!({
                "code": std.code(),
                "name": std.name(),
                "custom": false,
            })).collect::<Vec<_>>(),
            "active": m.standard_code(),
        }));
    };
    let delete = flag(c, p, "delete")?;
    let set = flag(c, p, "set")?;
    let from_project = flag(c, p, "from_project")?;
    let rename = name_param(c, p, "rename")?;
    let like = name_param(c, p, "like")?;
    let m = s.model_mut();
    if delete {
        if matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name) {
            return Err(bad(c, format!("`{name}` is the project's standard; follow another before deleting it")));
        }
        if let Some((used, _)) = m.standards.iter().find(|(_, d)| d.base.as_ref().and_then(|b| b.custom.as_deref()) == Some(name.as_str()))
        {
            return Err(bad(c, format!("`{name}` is the standard `{used}` is based on; delete or base it another way first")));
        }
        if m.standards.remove(&name).is_none() {
            return Err(bad(c, format!("there's no technical standard `{name}` of the project's")));
        }
        return Ok(json!({"deleted": name}));
    }
    if let Some(to) = rename {
        if to == name {
            return Ok(json!({"name": name}));
        }
        if TechnicalStandard::from_code(&to).is_some() {
            return Err(bad(c, format!("`{to}` is a code or name of a built-in standard; name it another way")));
        }
        if m.standards.contains_key(&to) {
            return Err(bad(c, format!("there's already a technical standard `{to}` in the project")));
        }
        let Some(mut definition) = m.standards.remove(&name) else {
            return Err(bad(c, format!("there's no technical standard `{name}` of the project's")));
        };
        let before = definition.clone();
        definition.name = to.clone();
        definition.name_owned_types(&to);
        m.standards.insert(to.clone(), definition.clone());
        // Every type and family the standard owns moves with it, in the project and in everything that names one.
        let moved = |old: Option<&String>, new: Option<&String>| old.cloned().zip(new.cloned()).filter(|(o, n)| o != n);
        if let Some((old, new)) = moved(before.level_type_name.as_ref(), definition.level_type_name.as_ref()) {
            if let Some(value) = m.level_types.remove(&old) {
                m.level_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::LevelType, &old, &new);
        }
        if let Some((old, new)) = moved(before.spot_type_name.as_ref(), definition.spot_type_name.as_ref()) {
            if let Some(value) = m.spot_elevation_types.remove(&old) {
                m.spot_elevation_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::SpotElevationType, &old, &new);
        }
        if let Some((old, new)) = moved(before.section_type_name.as_ref(), definition.section_type_name.as_ref()) {
            if let Some(value) = m.section_types.remove(&old) {
                m.section_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::SectionType, &old, &new);
        }
        if let Some((old, new)) = moved(before.elevation_type_name.as_ref(), definition.elevation_type_name.as_ref()) {
            if let Some(value) = m.elevation_types.remove(&old) {
                m.elevation_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::ElevationType, &old, &new);
        }
        for (size, old) in before.text_types.iter().map(|(n, t)| (t.size, n.clone())) {
            let new = format!("{to} – Text {size:.1}");
            if old != new {
                if let Some(value) = m.text_types.remove(&old) {
                    m.text_types.insert(new.clone(), value);
                }
                rename_entry(m, &LibKind::TextType, &old, &new);
            }
        }
        for old in before.annotation_families.keys() {
            let suffix = old.split_once(" – ").map_or(old.as_str(), |(_, suffix)| suffix);
            let new = format!("{to} – {suffix}");
            if old != &new {
                if let Some(value) = m.families.remove(old) {
                    m.families.insert(new.clone(), value);
                }
                rename_entry(m, &LibKind::Family, old, &new);
            }
        }
        rename_entry(m, &LibKind::Standard, &name, &to);
        return Ok(json!({"name": to, "standard": definition, "renamed": name}));
    }
    let creating = !m.standards.contains_key(&name);
    if !creating && p.as_object().is_some_and(|o| o.keys().all(|k| k == "name")) {
        let m = &*s.model;
        let definition = m.standards.get(&name);
        return Ok(json!({
            "name": name,
            "standard": definition,
            "active": matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name),
            "locked": m.standard_locked(),
            "created": false,
        }));
    }
    if creating {
        if TechnicalStandard::from_code(&name).is_some() {
            return Err(bad(c, format!("`{name}` is a code or name of a built-in standard; name it another way")));
        }
        if m.standards.len() >= crate::standards::MAX_STANDARDS {
            return Err(bad(
                c,
                format!("the project has {} technical standards; it holds up to {}", m.standards.len(), crate::standards::MAX_STANDARDS),
            ));
        }
    } else if like.is_some() {
        return Err(bad(c, format!("`{name}` is a standard already; change its fields, not the one it starts from")));
    }
    let mut definition = if creating {
        let (definition, base) = match like.as_deref() {
            Some(like) => match TechnicalStandard::from_code(like) {
                Some(std) => (std.definition().clone(), Some(StandardBase { builtin: Some(std), custom: None })),
                None => match m.standards.get(like) {
                    Some(d) => (d.clone(), Some(StandardBase { builtin: d.base_builtin(), custom: Some(like.to_string()) })),
                    None => {
                        return Err(bad(c, format!("there's no built-in technical standard or one of the project's called `{like}`")));
                    }
                },
            },
            None if from_project => {
                let base = match &m.standard {
                    Some(StandardRef::Custom(active)) => {
                        Some(StandardBase { builtin: m.standard_definition().base_builtin(), custom: Some(active.clone()) })
                    }
                    Some(StandardRef::Builtin(std)) => Some(StandardBase { builtin: Some(*std), custom: None }),
                    None => None,
                };
                (m.standard_definition().into_owned(), base)
            }
            None => (TechnicalStandard::Iso.definition().clone(), None),
        };
        let mut definition = definition;
        definition.name = name.clone();
        definition.base = base;
        if from_project {
            definition.line_weights = m.line_weights().into_owned();
            // The categories the standard owns take the project's effective pens, the ones it starts with too, so editing any
            // of them is kept by the copy.
            let mut styles = definition.object_styles.clone();
            for category in styles.keys().cloned().collect::<Vec<_>>() {
                styles.insert(category.clone(), m.object_style(&category));
            }
            for category in m.object_styles.keys() {
                styles.insert(category.clone(), m.object_style(category));
            }
            definition.object_styles = styles;
            // A standard owns one level head, one spot elevation, one section, one elevation and one text type: the ones
            // the project reads now.
            let level = m
                .adopt_dimension_types
                .then(|| m.adopted_level_type_name())
                .flatten()
                .or_else(|| crate::elevation_types::default_level_type(&m.level_types).cloned());
            definition.level_heads = level.and_then(|name| m.level_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let spot = m
                .adopt_dimension_types
                .then(|| m.adopted_spot_type_name())
                .flatten()
                .or_else(|| crate::elevation_types::default_spot_type(&m.spot_elevation_types).cloned());
            definition.spot_elevations =
                spot.and_then(|name| m.spot_elevation_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let section = m
                .adopt_dimension_types
                .then(|| m.adopted_section_type_name())
                .flatten()
                .or_else(|| crate::headings::default_section_type(&m.section_types).cloned());
            definition.section_types =
                section.and_then(|name| m.section_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let elevation = m
                .adopt_dimension_types
                .then(|| m.adopted_elevation_type_name())
                .flatten()
                .or_else(|| crate::headings::default_elevation_type(&m.elevation_types).cloned());
            definition.elevation_types =
                elevation.and_then(|name| m.elevation_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let text = m.adopted_text_type_name().or_else(|| crate::text::default_types().keys().next().cloned());
            definition.text_types = text.and_then(|name| m.text_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            // The annotation families those types draw with are the copy's too.
            let mut headings: Vec<&crate::headings::Heading> = Vec::new();
            if let Some((_, t)) = definition.adopted_level_head() {
                headings.push(&t.heading);
            }
            if let Some((_, t)) = definition.adopted_spot_elevation() {
                headings.push(&t.heading);
            }
            if let Some((_, t)) = definition.adopted_section_type() {
                headings.push(&t.heading);
            }
            if let Some((_, t)) = definition.adopted_elevation_type() {
                headings.push(&t.heading);
            }
            let families: Vec<String> = headings.iter().filter_map(|h| h.family.as_ref().map(|f| f.family.clone())).collect();
            definition.annotation_families.clear();
            for family in families {
                if let Some(owned) = m.families.get(&family) {
                    definition.annotation_families.insert(family, owned.clone());
                }
            }
        }
        // Each preset owns types of its own, named after it, as its dimension type is: a copy never writes over another
        // standard's level head, spot elevation, section, elevation, text type or family.
        definition.name_owned_types(&name);
        // One of each belongs to the standard; other types of the project stay the project's.
        if let Some((name, t)) = definition.adopted_level_head().map(|(name, t)| (name.clone(), t.clone())) {
            definition.level_heads = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_spot_elevation().map(|(name, t)| (name.clone(), t.clone())) {
            definition.spot_elevations = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_section_type().map(|(name, t)| (name.clone(), t.clone())) {
            definition.section_types = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_elevation_type().map(|(name, t)| (name.clone(), t.clone())) {
            definition.elevation_types = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_text_type().map(|(name, t)| (name.clone(), t.clone())) {
            definition.text_types = BTreeMap::from([(name, t)]);
        }
        definition
    } else {
        let Some(definition) = m.standards.get(&name).cloned() else {
            return Err(bad(c, format!("there's no technical standard `{name}` of the project's")));
        };
        if from_project {
            return Err(bad(c, format!("`{name}` is a standard already; `from_project` starts a new one from the project")));
        }
        definition
    };
    let mut value = serde_json::to_value(&definition).map_err(|e| bad(c, e.to_string()))?;
    if let Some(o) = value.as_object_mut() {
        for (key, given) in p.as_object().into_iter().flatten() {
            if !control.contains(&key.as_str()) {
                o.insert(key.clone(), given.clone());
            }
        }
    }
    definition = serde_json::from_value(value).map_err(|e| bad(c, format!("its fields are those of a technical standard: {e}")))?;
    definition.name = name.clone();
    definition.check().map_err(|e| bad(c, e))?;
    m.standards.insert(name.clone(), definition.clone());
    let active = matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name);
    let edits = p.as_object().is_some_and(|o| o.keys().any(|k| !control.contains(&k.as_str())));
    if set || (active && edits) {
        // A copy made from the project keeps the project's units: Duplicate changes no drawing.
        let adapt_units = set && !from_project;
        // Adopting dimension types is a project setting: editing a standard keeps it as it is.
        let adopt = m.adopt_dimension_types;
        m.apply_standard(StandardRef::Custom(name.clone()), true, true, adapt_units, true, adopt);
    }
    let m = &*s.model;
    Ok(json!({
        "name": name,
        "standard": definition,
        "active": matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name),
        "locked": m.standard_locked(),
        "created": creating,
    }))
}

/// A standard as a `.bimstd` file holds it.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StandardFile {
    format: String,
    version: u32,
    standard: crate::standards::StandardDefinition,
}

/// The most a `.bimstd` holds; a standard is bounded far below it.
pub(super) const MAX_STANDARD_FILE: usize = 4 << 20;

pub(super) fn custom_standard_export(s: &mut Session, p: &Value) -> R {
    let c = "custom_standard_export";
    only(c, p, &["name", "path"])?;
    let name = name_param(c, p, "name")?.ok_or_else(|| bad(c, "`name`, a standard of the project's, is required"))?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the .bimstd file to write, is required"))?;
    let definition =
        s.model.standards.get(&name).cloned().ok_or_else(|| bad(c, format!("there's no technical standard `{name}` of the project's")))?;
    let file = StandardFile { format: "bimcraft-standard".into(), version: 1, standard: definition };
    let text = serde_json::to_string_pretty(&file).map_err(|e| bad(c, e.to_string()))?;
    let path = crate::files::named(PathBuf::from(path), &[crate::files::STANDARD]);
    std::fs::write(&path, text).map_err(|e| bad(c, format!("writing {}: {e}", path.display())))?;
    Ok(json!({"name": name, "path": path.to_string_lossy()}))
}

pub(super) fn custom_standard_import(s: &mut Session, p: &Value) -> R {
    use crate::standards::{StandardRef, TechnicalStandard};
    let c = "custom_standard_import";
    only(c, p, &["path", "name", "set", "replace"])?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, a .bimstd file, is required"))?;
    let text = std::fs::read_to_string(&path).map_err(|e| bad(c, format!("reading {path}: {e}")))?;
    if text.len() > MAX_STANDARD_FILE {
        return Err(bad(c, format!("{path} is larger than a standard's file holds, {MAX_STANDARD_FILE} bytes")));
    }
    let value: Value = serde_json::from_str(&text).map_err(|e| bad(c, format!("{path} isn't a .bimstd file: {e}")))?;
    let mut definition: crate::standards::StandardDefinition = if value.get("standard").is_some() {
        let format = value.get("format").and_then(Value::as_str).unwrap_or_default();
        if format != "bimcraft-standard" {
            return Err(bad(c, format!("{path} isn't a BIMCraft standard file: its format is `{format}`")));
        }
        serde_json::from_value(value.get("standard").cloned().unwrap_or_default()).map_err(|e| bad(c, format!("{path}: {e}")))?
    } else {
        serde_json::from_value(value).map_err(|e| bad(c, format!("{path}: {e}")))?
    };
    let name = name_param(c, p, "name")?.unwrap_or_else(|| definition.name.clone());
    if TechnicalStandard::from_code(&name).is_some() {
        return Err(bad(c, format!("`{name}` is a code or name of a built-in standard; name it another way")));
    }
    let replace = flag(c, p, "replace")?;
    let set = flag(c, p, "set")?;
    let m = s.model_mut();
    let existing = m.standards.contains_key(&name);
    if existing && !replace {
        return Err(bad(c, format!("there's already a technical standard `{name}`; give `name` or `replace: true`")));
    }
    if !existing && m.standards.len() >= crate::standards::MAX_STANDARDS {
        return Err(bad(
            c,
            format!("the project has {} technical standards; it holds up to {}", m.standards.len(), crate::standards::MAX_STANDARDS),
        ));
    }
    definition.name = name.clone();
    definition.check().map_err(|e| bad(c, e))?;
    m.standards.insert(name.clone(), definition);
    if set {
        let adopt = m.adopt_dimension_types;
        m.apply_standard(StandardRef::Custom(name.clone()), true, true, false, true, adopt);
    }
    let m = &*s.model;
    Ok(json!({"name": name, "imported": !existing, "replaced": existing, "set": m.standard_code() == Some(name.as_str())}))
}

pub(super) fn building_code(s: &mut Session, p: &Value) -> R {
    crate::codes::command::building_code(s, p)
}

pub(super) fn building_code_export(s: &mut Session, p: &Value) -> R {
    crate::codes::command::building_code_export(s, p)
}

pub(super) fn building_code_import(s: &mut Session, p: &Value) -> R {
    crate::codes::command::building_code_import(s, p)
}

pub(super) fn code_rules(s: &mut Session, p: &Value) -> R {
    crate::codes::command::code_rules(s, p)
}

pub(super) fn site_climate(s: &mut Session, p: &Value) -> R {
    crate::codes::command::site_climate(s, p)
}

pub(super) fn code_check(s: &mut Session, p: &Value) -> R {
    crate::codes::command::code_check(s, p)
}

/// `stair_sketch`: a stair made by its runs and turns becomes one drawn by hand, every riser a line of its own.
pub(super) fn stair_sketch(s: &mut Session, p: &Value) -> R {
    let c = "stair_sketch";
    only(c, p, &["id", "back"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    // Back: the stair it was before it was converted.
    if flag(c, p, "back")? {
        let Some(was) = st.unsketched.clone() else {
            return Err(bad(c, format!("stair {id} wasn't converted from a stair laid out, so there is nothing to go back to")));
        };
        let mut made = st.clone();
        made.sketch.clear();
        made.unsketched = None;
        let crate::model::Unsketched { start, angle, landings, path, spiral, line, offset } = *was;
        (made.start, made.angle, made.landings, made.path, made.spiral, made.line, made.offset) =
            (start, angle, landings, path, spiral, line, offset);
        if let Some(Element::Stair(old)) = s.model_mut().elements.get_mut(id) {
            *old = made;
        }
        return Ok(json!({"id": id, "back": true}));
    }
    if !st.sketch.is_empty() {
        return Err(bad(c, format!("stair {id} is drawn by hand already")));
    }
    let Some(steps) = stairs::as_sketch(m, st) else {
        return Err(bad(
            c,
            format!("stair {id} can't be made a sketch yet: one round an arc, or with a landing at its foot, isn't converted"),
        ));
    };
    let mut made = st.clone();
    made.unsketched = Some(Box::new(crate::model::Unsketched {
        start: st.start,
        angle: st.angle,
        landings: st.landings.clone(),
        path: st.path.clone(),
        spiral: st.spiral,
        line: st.line,
        offset: st.offset,
    }));
    made.spiral = None;
    made.sketch = steps
        .into_iter()
        .map(|s| crate::model::SketchStep { riser: s.riser.map(micron), outline: s.outline.into_iter().map(micron).collect() })
        .collect();
    made.landings.clear();
    made.path.clear();
    (made.line, made.offset) = (Default::default(), 0.0);
    if let [a, b, ..] = made.sketch.as_slice() {
        let way = b.mid() - a.mid();
        (made.start, made.angle) = (micron(a.mid()), degrees(way.1.atan2(way.0).to_degrees()));
    }
    let risers = made.sketch.len();
    if let Some(Element::Stair(old)) = s.model_mut().elements.get_mut(id) {
        *old = made;
    }
    Ok(json!({"id": id, "risers": risers}))
}

/// `stair_opening`: the floors over a stair cut open where they leave less than the headroom.
pub(super) fn stair_opening(s: &mut Session, p: &Value) -> R {
    let c = "stair_opening";
    only(c, p, &["id", "headroom", "margin"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    // How far the opening reaches past the steps under it, all round.
    let margin = match num(c, p, "margin")? {
        Some(x) if (0.0..=2000.0).contains(&x) => x,
        Some(x) => return Err(bad(c, format!("`margin` is 0 to 2000 mm, not {x}"))),
        None => 0.0,
    };
    let least = match num(c, p, "headroom")? {
        Some(h) if (0.0..=10_000.0).contains(&h) => h,
        Some(h) => return Err(bad(c, format!("`headroom` is 0 to 10000 mm, not {h}"))),
        None => m.stair_rules().headroom,
    };
    let mut made: Vec<Shaft> = Vec::new();
    let mut floors = Vec::new();
    for (floor, _, rings) in stairs::headroom(m, st, least) {
        let Some(Element::Floor(f)) = m.elements.get(floor) else { continue };
        let thickness = m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness);
        floors.push(floor);
        // Through the floor alone: from just under it to just over it.
        made.extend(stairs::united(&rings).into_iter().map(|mut boundary| {
            if geom::area(&boundary) < 0.0 {
                boundary.reverse();
            }
            if margin > 0.0 {
                boundary = geom::grow(&boundary, margin);
            }
            let boundary = boundary.into_iter().map(micron).collect();
            Shaft {
                level: f.level,
                boundary,
                openings: Vec::new(),
                top_level: None,
                height: thickness + 2.0,
                base_offset: f.offset - thickness - 1.0,
                sketch: Vec::new(),
            }
        }));
    }
    let m = s.model_mut();
    let shafts: Vec<Id> = made.into_iter().map(|sh| m.insert(Element::Shaft(sh))).collect();
    Ok(json!({"id": id, "headroom": least, "floors": floors, "shafts": shafts}))
}

/// `stair_solve`: the stairs nearest one that fit the project's building code, and with `apply`, one of them made.
pub(super) fn stair_solve(s: &mut Session, p: &Value) -> R {
    use crate::codes;
    let c = "stair_solve";
    only(c, p, &["id", "lock", "apply"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    let mut locks = codes::Locks::default();
    let named: Option<Vec<String>> = shaped(c, p, "lock", "[risers | tread | width | landings, …]")?;
    for l in named.into_iter().flatten() {
        match l.as_str() {
            "risers" => locks.risers = true,
            "tread" => locks.tread = true,
            "width" => locks.width = true,
            "landings" => locks.landings = true,
            other => return Err(bad(c, format!("`lock` names risers, tread, width or landings, not `{other}`"))),
        }
    }
    let proposals = codes::solve(m, st, locks);
    let Some(which) = num(c, p, "apply")? else {
        let inside = proposals.first().is_some_and(|p| p.changes.is_empty());
        return Ok(
            json!({"id": id, "code": m.building_code().code, "inside": inside, "proposals": if inside { Vec::new() } else { proposals }}),
        );
    };
    let chosen =
        (which.fract() == 0.0 && which >= 1.0).then(|| proposals.get(which as usize - 1)).flatten().filter(|p| !p.changes.is_empty());
    let Some(chosen) = chosen else {
        return Err(bad(c, format!("`apply` is the number of a proposal, 1 to {}, as `stair_solve` lists them", proposals.len())));
    };
    let made = chosen.applied(st);
    let reply = json!({"id": id, "applied": chosen});
    if let Some(Element::Stair(old)) = s.model_mut().elements.get_mut(id) {
        *old = made;
    }
    Ok(reply)
}

pub(super) fn stair_check(s: &mut Session, p: &Value) -> R {
    let c = "stair_check";
    only(c, p, &["ids"])?;
    let m = &s.model;
    let ids: Vec<Id> = if absent(p.get("ids")) {
        m.elements.iter().filter(|(_, e)| matches!(e, Element::Stair(_))).map(|(id, _)| *id).collect()
    } else {
        ids_param(c, m, p)?
    };
    let mut count = 0;
    let mut stairs = Vec::new();
    for id in ids {
        let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
        let (n, riser, _) = m.flight(st);
        let findings = crate::codes::stair_findings(m, st);
        count += findings.len();
        stairs.push(json!({
            "id": id, "risers": n, "riser": hundredth(riser), "going": st.tread, "step": hundredth(2.0 * riser + st.tread),
            "findings": findings,
        }));
    }
    Ok(json!({"code": m.building_code().code, "stairs": stairs, "count": count}))
}

pub(super) fn units(s: &mut Session, p: &Value) -> R {
    let c = "units";
    only(
        c,
        p,
        &[
            "length",
            "decimals",
            "rounding",
            "signs",
            "area",
            "volume",
            "slope",
            "mass_density",
            "time",
            "speed",
            "currency",
            "decimal_style",
            "format",
        ],
    )?;
    let units = match string(c, p, "length")? {
        Some(name) => Units::from_name(&name).ok_or_else(|| bad(c, format!("`length` is mm, cm, m, in, ft or ft-in, not `{name}`")))?,
        None => s.model.units,
    };
    let decimals = match p.get("decimals") {
        // The places of one unit are not another's: new units start at their fewest.
        None => s.model.decimals.filter(|_| units == s.model.units),
        Some(Value::Null) => None,
        Some(v) => {
            let range = units.decimals().ok_or_else(|| {
                bad(
                    c,
                    format!(
                        "inches and feet-inches show sixteenths of an inch and take no `decimals`: use mm, cm, m or ft, or null, not {v}"
                    ),
                )
            })?;
            let d = v.as_u64().and_then(|d| u8::try_from(d).ok()).filter(|d| range.contains(d)).ok_or_else(|| {
                bad(
                    c,
                    format!(
                        "`decimals` is {} to {} in {} (null for the {} drawings show), not {v}",
                        range.start(),
                        range.end(),
                        units.name(),
                        units.fewest().unwrap_or(*range.start())
                    ),
                )
            })?;
            // The fewest are what none shows.
            Some(d).filter(|d| Some(*d) != units.fewest())
        }
    };
    // How many places before the point lengths round to: absent leaves it (and a change of units takes it away), null
    // resets it, 1, 2 or 3 round to the nearest 10, 100 or 1000.
    let rounding = match p.get("rounding") {
        None => s.model.rounding.filter(|_| units == s.model.units),
        Some(Value::Null) => None,
        Some(v) => {
            let n = v
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| (1..=6).contains(n))
                .ok_or_else(|| bad(c, format!("`rounding` is 1, 2 or 3 (to the nearest 10, 100 or 1000) up to 6, or null, not {v}")))?;
            Some(n)
        }
    };
    // Absent leaves the signs as they are; null resets them to each kind of value's own.
    let signs = match p.get("signs") {
        None => s.model.signs.clone(),
        Some(Value::Null) => None,
        Some(v) => {
            let positive = v
                .get("positive")
                .and_then(Value::as_str)
                .ok_or_else(|| bad(c, "`signs` is {positive: always|never, zero: signed|plain}, or null"))?;
            let zero = v
                .get("zero")
                .and_then(Value::as_str)
                .ok_or_else(|| bad(c, "`signs` is {positive: always|never, zero: signed|plain}, or null"))?;
            let mut signs = crate::dims::Signs::from_names(positive, zero).ok_or_else(|| {
                bad(c, format!("`signs` is `positive` always or never and `zero` signed or plain, not `{positive}`, `{zero}`"))
            })?;
            match v.get("suffix") {
                None => {}
                Some(value) => {
                    signs.suffix = value.as_bool().ok_or_else(|| bad(c, format!("`signs.suffix` is true or false, not {value}")))?;
                }
            }
            match v.get("text") {
                None | Some(Value::Null) => {}
                Some(value) => {
                    let text = value.as_str().ok_or_else(|| bad(c, format!("`signs.text` is text, not {value}")))?;
                    let text = text.trim();
                    if text.chars().count() > 12 || text.chars().any(char::is_control) {
                        return Err(bad(c, "`signs.text` is one line of up to 12 characters"));
                    }
                    signs.text = (!text.is_empty()).then(|| text.to_string());
                }
            }
            if v.as_object().is_some_and(|o| o.keys().any(|k| !matches!(k.as_str(), "positive" | "zero" | "suffix" | "text"))) {
                return Err(bad(c, "`signs` holds `positive`, `zero`, `suffix` and `text` alone"));
            }
            Some(signs)
        }
    };
    // The other kinds of value's units; absent leaves them, null resets them to what the length units imply.
    let mut display = s.model.display.clone();
    for key in ["area", "volume", "slope", "mass_density", "time", "speed"] {
        match p.get(key) {
            None => {}
            Some(Value::Null) => match key {
                "area" => display.area = None,
                "volume" => display.volume = None,
                "slope" => display.slope = None,
                "mass_density" => display.mass_density = None,
                "time" => display.time = None,
                "speed" => display.speed = None,
                _ => {}
            },
            Some(v) => {
                let named = v.as_str().ok_or_else(|| bad(c, format!("`{key}` is a unit's name, or null, not {v}")))?;
                match key {
                    "area" => {
                        display.area = Some(
                            crate::units::AreaUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`area` is mm2, cm2, m2, in2 or ft2, not `{named}`")))?,
                        )
                    }
                    "volume" => {
                        display.volume = Some(
                            crate::units::VolumeUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`volume` is mm3, cm3, m3, in3 or ft3, not `{named}`")))?,
                        )
                    }
                    "slope" => {
                        display.slope = Some(
                            crate::units::SlopeUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`slope` is deg or percent, not `{named}`")))?,
                        )
                    }
                    "mass_density" => {
                        display.mass_density = Some(
                            crate::units::MassDensityUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`mass_density` is kg-m3 or lb-ft3, not `{named}`")))?,
                        )
                    }
                    "time" => {
                        display.time = Some(
                            crate::units::TimeUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`time` is s, min or h, not `{named}`")))?,
                        )
                    }
                    "speed" => {
                        display.speed = Some(
                            crate::units::SpeedUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`speed` is m-s, km-h, ft-s or mph, not `{named}`")))?,
                        )
                    }
                    _ => return Err(bad(c, format!("`{key}` is not a unit"))),
                }
            }
        }
    }
    match p.get("currency") {
        None => {}
        Some(Value::Null) => display.currency = None,
        Some(v) => {
            let symbol = v.as_str().ok_or_else(|| bad(c, format!("`currency` is a symbol such as `$`, or null, not {v}")))?;
            if symbol.chars().count() > 8 {
                return Err(bad(c, "`currency` is a symbol of up to 8 characters"));
            }
            display.currency = Some(symbol.to_string());
        }
    }
    match p.get("decimal_style") {
        None => {}
        Some(Value::Null) => display.decimal_style = crate::units::DecimalStyle::default(),
        Some(v) => {
            let name = v.as_str().ok_or_else(|| bad(c, format!("`decimal_style` is a name such as `dot-comma`, not {v}")))?;
            display.decimal_style = crate::units::DecimalStyle::from_name(name)
                .ok_or_else(|| bad(c, format!("`decimal_style` is dot-comma, comma-dot, space-dot or none-dot, not `{name}`")))?;
        }
    }
    if let Some(v) = p.get("format") {
        let object = v
            .as_object()
            .ok_or_else(|| bad(c, "`format` is {quantity: length|area|volume|angle|slope|mass_density|time|speed|currency, …}"))?;
        let quantity = object.get("quantity").and_then(Value::as_str).and_then(crate::units::Quantity::from_name).ok_or_else(|| {
            bad(c, "`format` names `quantity`: length, area, volume, angle, slope, mass_density, time, speed or currency")
        })?;
        let o = display.options_mut(quantity);
        for key in [
            "show_units",
            "positive",
            "zero",
            "suppress_trailing_zeros",
            "suppress_zero_feet",
            "digit_grouping",
            "suppress_spaces",
            "rounding",
            "decimals",
            "symbol",
            "suffix",
            "text",
        ] {
            let Some(value) = object.get(key) else { continue };
            match key {
                "show_units" => {
                    o.show_units = match value {
                        Value::Null => None,
                        v => Some(v.as_bool().ok_or_else(|| bad(c, format!("`format.show_units` is true or false, not {v}")))?),
                    }
                }
                "positive" => {
                    o.positive = match value {
                        Value::Null => None,
                        v => Some(
                            crate::dims::PositiveSign::from_name(
                                v.as_str().ok_or_else(|| bad(c, format!("`format.positive` is always or never, not {v}")))?,
                            )
                            .ok_or_else(|| bad(c, format!("`format.positive` is always or never, not {v}")))?,
                        ),
                    }
                }
                "zero" => {
                    o.zero = match value {
                        Value::Null => None,
                        v => Some(
                            crate::dims::ZeroSign::from_name(
                                v.as_str().ok_or_else(|| bad(c, format!("`format.zero` is signed or plain, not {v}")))?,
                            )
                            .ok_or_else(|| bad(c, format!("`format.zero` is signed or plain, not {v}")))?,
                        ),
                    }
                }
                "rounding" => {
                    o.rounding = match value {
                        Value::Null => None,
                        v => Some(
                            v.as_u64()
                                .and_then(|n| u8::try_from(n).ok())
                                .filter(|n| (1..=6).contains(n))
                                .ok_or_else(|| bad(c, format!("`format.rounding` is 1 to 6 (before the point), or null, not {v}")))?,
                        ),
                    }
                }
                "decimals" => {
                    o.decimals = match value {
                        Value::Null => None,
                        v => Some(
                            v.as_u64()
                                .and_then(|n| u8::try_from(n).ok())
                                .filter(|n| *n <= 6)
                                .ok_or_else(|| bad(c, format!("`format.decimals` is 0 to 6, or null, not {v}")))?,
                        ),
                    }
                }
                "symbol" => {
                    o.symbol = match value {
                        Value::Null => None,
                        v => {
                            let t = v.as_str().ok_or_else(|| bad(c, format!("`format.symbol` is text, not {v}")))?;
                            if t.chars().count() > 12 || t.contains(['\n', '\r']) {
                                return Err(bad(c, "`format.symbol` is one line of up to 12 characters"));
                            }
                            Some(t.to_string())
                        }
                    }
                }
                "suffix" => {
                    o.suffix = match value {
                        Value::Null => false,
                        v => v.as_bool().ok_or_else(|| bad(c, format!("`format.suffix` is true or false, not {v}")))?,
                    }
                }
                "text" => {
                    o.text = match value {
                        Value::Null => None,
                        v => {
                            let t = v.as_str().ok_or_else(|| bad(c, format!("`format.text` is text, not {v}")))?;
                            let t = t.trim();
                            if t.chars().count() > 12 || t.chars().any(char::is_control) {
                                return Err(bad(c, "`format.text` is one line of up to 12 characters"));
                            }
                            (!t.is_empty()).then(|| t.to_string())
                        }
                    }
                }
                _ => {
                    let on = value.as_bool().ok_or_else(|| bad(c, format!("`format.{key}` is true or false, not {value}")))?;
                    match key {
                        "suppress_trailing_zeros" => o.suppress_trailing_zeros = on,
                        "suppress_zero_feet" => o.suppress_zero_feet = on,
                        "digit_grouping" => o.digit_grouping = on,
                        "suppress_spaces" => o.suppress_spaces = on,
                        _ => {}
                    }
                }
            }
        }
        if o == &crate::units::FormatOptions::default() {
            display.formats.remove(quantity.name());
        }
    }
    if units != s.model.units
        || decimals != s.model.decimals
        || rounding != s.model.rounding
        || signs != s.model.signs
        || display != s.model.display
    {
        let m = s.model_mut();
        (m.units, m.decimals, m.rounding, m.signs, m.display) = (units, decimals, rounding, signs, display);
    }
    Ok(json!({
        "length": s.model.units.name(),
        "decimals": s.model.decimals_shown(),
        "rounding": s.model.rounding,
        "signs": s.model.signs.clone(),
        "display": s.model.display,
    }))
}

pub(super) fn halftone(s: &mut Session, p: &Value) -> R {
    let c = "halftone";
    only(c, p, &["fade"])?;
    match p.get("fade") {
        v if absent(v) => {}
        Some(v) => {
            let fade = v
                .as_u64()
                .filter(|n| (1..=100).contains(n))
                .ok_or_else(|| bad(c, format!("`fade` is how far toward the paper halftone draws, 1 to 100 percent, not {v}")))?;
            let fade = u8::try_from(fade).unwrap_or(crate::graphics::HALFTONE);
            if fade != s.model.halftone {
                s.model_mut().halftone = fade;
            }
        }
        None => {}
    }
    Ok(json!({"fade": s.model.halftone}))
}

pub(super) fn room_area(s: &mut Session, p: &Value) -> R {
    let c = "room_area";
    only(c, p, &["at"])?;
    if p.get("at").is_some_and(|v| !v.is_string()) {
        return Err(bad(c, "`at` is centre or finish"));
    }
    if let Some(name) = string(c, p, "at")? {
        let at = RoomArea::parse(&name).ok_or_else(|| bad(c, format!("`at` is centre or finish, not `{name}`")))?;
        if at != s.model.room_area {
            s.model_mut().room_area = at;
        }
    }
    Ok(json!({"at": s.model.room_area.name()}))
}

pub(super) fn georeference(s: &mut Session, p: &Value) -> R {
    let c = "georeference";
    const TEXTS: [&str; 5] = ["description", "geodetic_datum", "vertical_datum", "map_projection", "map_zone"];
    const NUMBERS: [&str; 5] = ["eastings", "northings", "height", "rotation", "scale"];
    let keys: Vec<&str> = ["crs", "clear"].into_iter().chain(TEXTS).chain(NUMBERS).collect();
    only(c, p, &[&keys[..], &["search", "limit"]].concat())?;
    // A map system found by its code, by the words of its name, or by a place: changing nothing.
    if let Some(text) = string(c, p, "search")? {
        let limit = match p.get("limit") {
            v if absent(v) => 20,
            Some(v) => {
                v.as_u64().filter(|n| (1..=500).contains(n)).ok_or_else(|| bad(c, format!("`limit` must be 1 to 500, got {v}")))? as usize
            }
            None => 20,
        };
        let found: Vec<Value> = crate::crs::search(&text, limit).iter().map(crate::crs::Info::json).collect();
        let places: Vec<Value> = crate::places::find(&text, limit).iter().map(crate::places::Place::json).collect();
        return Ok(json!({"found": found, "places": places}));
    }
    let given = keys.iter().filter(|k| **k != "clear").any(|k| !absent(p.get(*k)));
    match p.get("clear") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(true)) if !given => {
            if s.model.georeference.is_some() {
                s.model_mut().georeference = None;
            }
            return Ok(json!({"georeference": null}));
        }
        Some(Value::Bool(true)) => return Err(bad(c, "`clear` takes the georeference away, and nothing else with it")),
        Some(Value::Bool(false)) => {}
        Some(_) => return Err(bad(c, "`clear` is true or false")),
    }
    if given {
        // Any of its numbers makes one: a site needs no coordinate reference system.
        let mut g = s.model.site().clone();
        if let Some(crs) = string(c, p, "crs")? {
            g.crs = crs.trim().to_string();
            // A known EPSG code must be a map grid, and names itself where no description is given.
            if let Some(code) = crate::crs::code(&g.crs).filter(|code| crate::crs::known(*code)) {
                let map = crate::crs::lookup(code).map_err(|e| bad(c, e))?;
                if absent(p.get("description")) {
                    g.description = Some(map.name);
                }
            }
        }
        let mut texts = [&mut g.description, &mut g.geodetic_datum, &mut g.vertical_datum, &mut g.map_projection, &mut g.map_zone];
        for (key, field) in TEXTS.into_iter().zip(texts.iter_mut()) {
            if let Some(t) = string(c, p, key)? {
                **field = Some(t).filter(|t| !t.trim().is_empty());
            }
        }
        // Map coordinates run past the model's own (`num`'s `MAX_COORD`): `Georeference::check` bounds them.
        let mut numbers = [&mut g.eastings, &mut g.northings, &mut g.height, &mut g.rotation, &mut g.scale];
        for (key, field) in NUMBERS.into_iter().zip(numbers.iter_mut()) {
            if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
                **field = v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad(c, format!("`{key}` must be a number, got {v}")))?;
            }
        }
        g.check().map_err(|e| bad(c, e))?;
        if s.model.site() != &g {
            s.model_mut().set_site(g);
        }
    }
    Ok(json!({"georeference": s.model.georeference}))
}

/// `kind` `from` is called `to` now: its library entry, and everything that names it.
pub(crate) fn rename_entry(m: &mut Model, kind: &LibKind, from: &str, to: &str) {
    m.library.renamed(kind, from, to);
    m.lib_refs_mut(&mut |k, n| {
        if k == kind && n == from {
            *n = to.to_string();
        }
    });
}

/// An error naming the first key of `p` that isn't one of `keys`, the ones command `c` takes.
pub(crate) fn only(c: &str, p: &Value, keys: &[&str]) -> Result<(), String> {
    match p.as_object().and_then(|o| o.keys().find(|k| !keys.contains(&k.as_str()))) {
        Some(k) => Err(bad(c, format!("`{k}` isn't one of its parameters: {}", keys.join(", ")))),
        None => Ok(()),
    }
}

/// The name `p` gives under `key`, trimmed, unless it gives none or only spaces.
pub(crate) fn name_param(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    Ok(string(c, p, key)?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()))
}

pub(super) fn line_pattern(s: &mut Session, p: &Value) -> R {
    let c = "line_pattern";
    only(c, p, &["name", "segments", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"patterns": s.model.line_patterns}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.line_patterns.remove(&name).is_none() {
            return Err(bad(c, format!("there's no line pattern `{name}`")));
        }
        if let Some((user, _)) = m.line_styles.iter().find(|(_, st)| st.pattern.as_deref() == Some(&*name)) {
            return Err(bad(c, format!("`{name}` is line style `{user}`'s pattern; give it another first")));
        }
        if let Some((user, _)) = m.grid_types.iter().find(|(_, t)| t.line_pattern.as_deref() == Some(&*name)) {
            return Err(bad(c, format!("`{name}` is grid type `{user}`'s pattern; give it another first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let pattern = match (p.get("segments"), m.line_patterns.get(&name)) {
        (v, Some(was)) if absent(v) => was.clone(),
        (v, None) if absent(v) => {
            let there: Vec<&str> = m.line_patterns.keys().map(String::as_str).collect();
            return Err(bad(c, format!("there's no line pattern `{name}`; make one with `segments`{}", known_names(&there))));
        }
        (v, _) => serde_json::from_value(v.cloned().unwrap_or_default())
            .map_err(|e| bad(c, format!("`segments` is [{{\"dash\": mm}} | {{\"space\": mm}} | \"dot\", …]: {e}")))?,
    };
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.line_patterns.contains_key(&to) {
                return Err(bad(c, format!("there's already a line pattern `{to}`")));
            }
            m.line_patterns.remove(&name);
            rename_entry(m, &LibKind::LinePattern, &name, &to);
            to
        }
        _ => name,
    };
    if name.eq_ignore_ascii_case(crate::lines::SOLID) {
        return Err(bad(c, format!("{} is a line with no pattern; name it another way", crate::lines::SOLID)));
    }
    pattern.check(&name).map_err(|e| bad(c, e))?;
    if m.line_patterns.get(&name) != Some(&pattern) {
        m.line_patterns.insert(name.clone(), pattern.clone());
    }
    Ok(json!({"name": name, "segments": pattern}))
}

pub(super) fn line_style(s: &mut Session, p: &Value) -> R {
    let c = "line_style";
    only(c, p, &["name", "pen", "color", "pattern", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"styles": s.model.line_styles}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.line_styles.remove(&name).is_none() {
            return Err(bad(c, format!("there's no line style `{name}`")));
        }
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::DetailLine(l) if l.style == name)) {
            return Err(bad(c, format!("detail line {id} is drawn in `{name}`; give it another style first")));
        }
        let lineworked = |e: &Element| {
            graphics::graphics_of_element(e).is_some_and(|g| g.linework.iter().any(|l| l.style.as_deref() == Some(name.as_str())))
        };
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| lineworked(e)) {
            return Err(bad(c, format!("view {id} draws an edge in `{name}` with Linework; take it off first")));
        }
        // What a filled region or a detail group's member is drawn in: the style is kept, and the error says where.
        let uses = |e: &Element| match e {
            Element::DetailLine(l) => l.style == name,
            Element::FilledRegion(r) => {
                r.line_style.as_deref() == Some(name.as_str()) || r.sketch.iter().any(|l| l.style.as_deref() == Some(name.as_str()))
            }
            _ => false,
        };
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::FilledRegion(_)) && uses(e)) {
            return Err(bad(c, format!("filled region {id} is bounded in `{name}`; give it another line style first")));
        }
        if let Some((group, _)) = m.detail_groups.iter().find(|(_, g)| g.members.iter().any(|x| uses(&x.element))) {
            return Err(bad(c, format!("detail group `{group}` has a member drawn in `{name}`; ungroup it and change that member first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut style = match (m.line_styles.get(&name), p.get("pen")) {
        (Some(was), _) => was.clone(),
        (None, Some(_)) => LineStyle { pen: crate::pen::Pen::FINE, color: [0, 0, 0], pattern: None },
        (None, None) => return Err(bad(c, format!("there's no line style `{name}`; make one with `pen`"))),
    };
    if let Some(v) = p.get("pen").filter(|v| !v.is_null()) {
        style.pen = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`pen`: {e}")))?;
    }
    if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
        style.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
    }
    if let Some(v) = p.get("pattern") {
        style.pattern = match v {
            Value::Null => None,
            Value::String(n) if n.trim().eq_ignore_ascii_case(crate::lines::SOLID) => None,
            Value::String(n) => Some(n.trim().to_string()),
            v => return Err(bad(c, format!("`pattern` is a line pattern's name, or \"{}\", not {v}", crate::lines::SOLID))),
        };
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.line_styles.contains_key(&to) {
                return Err(bad(c, format!("there's already a line style `{to}`")));
            }
            m.line_styles.remove(&name);
            rename_entry(m, &LibKind::LineStyle, &name, &to);
            to
        }
        _ => name,
    };
    style.check(&name, &m.line_patterns).map_err(|e| bad(c, e))?;
    if m.line_styles.get(&name) != Some(&style) {
        m.line_styles.insert(name.clone(), style.clone());
    }
    Ok(json!({"name": name, "style": style}))
}

/// The keys of a curve's fields, as a command takes them.
pub(super) const CURVE_KEYS: &[&str] = &[
    "start",
    "end",
    "through",
    "arc",
    "points",
    "arcs",
    "closed",
    "centre",
    "radius",
    "radii",
    "angle",
    "span",
    "control",
    "knots",
    "fit",
    "start_tangent",
    "end_tangent",
];

/// The curve `p`'s curve fields give, checked: an error says which shape's fields to give.
pub(super) fn curve_param(c: &str, p: &Value) -> Result<crate::curves::Curve, String> {
    let fields: serde_json::Map<String, Value> = p
        .as_object()
        .map(|o| o.iter().filter(|(k, _)| CURVE_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let f: crate::curves::Fields =
        serde_json::from_value(Value::Object(fields)).map_err(|e| bad(c, format!("{e}: a line is {}", crate::curves::FORMS)))?;
    // Checked as given first, so that a rule names the number that was given: 359.9999999999° is rounded to 360 below, and
    // would be refused for turning a whole circle, where the rule that refuses it is how far its huge circle reaches.
    let given = f.curve().map_err(|e| bad(c, e))?;
    given.check("the line").map_err(|e| bad(c, e))?;
    let curve = rounded(given);
    curve.check("the line").map_err(|e| bad(c, e))?;
    Ok(curve)
}

/// A curve with its points to the micron and an arc's turn to a billionth of a degree, what was meant to be exact without
/// float noise (a quarter turn drawn from three clicks is 90, not 90.00000000000001); nothing else of it changes.
pub(super) fn rounded(c: crate::curves::Curve) -> crate::curves::Curve {
    use crate::curves::Curve;
    match c {
        Curve::Poly { points, arcs, closed } => {
            let arcs: Vec<f64> = arcs.into_iter().map(degrees).collect();
            let arcs = if arcs.iter().all(|a| *a == 0.0) { Vec::new() } else { arcs };
            Curve::Poly { points: points.into_iter().map(micron).collect(), arcs, closed }
        }
        Curve::Circle { centre, radius } => Curve::Circle { centre: micron(centre), radius },
        Curve::Ellipse { centre, radii, angle, span } => Curve::Ellipse { centre: micron(centre), radii, angle, span },
        Curve::Spline { control, knots } => Curve::Spline { control: control.into_iter().map(micron).collect(), knots },
        Curve::Fit { points, tangents } => Curve::Fit { points: points.into_iter().map(micron).collect(), tangents },
    }
}

pub(super) fn detail_line(s: &mut Session, p: &Value) -> R {
    let c = "detail_line";
    only(c, p, &[&["view", "level", "ceiling", "style", "insulation", "centre_mark", "cloud", "revision"], CURVE_KEYS].concat())?;
    let m = &s.model;
    let curve = curve_param(c, p)?;
    let insulation = num(c, p, "insulation")?;
    let centre_mark = flag(c, p, "centre_mark")?;
    let cloud = num(c, p, "cloud")?;
    let revision = string(c, p, "revision")?;
    let view = view_param(c, m, p, true)?;
    let style = match name_param(c, p, "style")? {
        Some(n) => n,
        // Thin Lines, in the project's language or the English of a file from before them.
        None => crate::lines::default_style(&m.line_styles, m.language)
            .cloned()
            .ok_or_else(|| bad(c, "the project has no line style; make one first"))?,
    };
    let ceiling = ceiling_param(c, m, p, view)?;
    let l = DetailLine { view: m.guid(view), ceiling, curve, style, insulation, centre_mark, cloud, revision };
    let id = s.model_mut().insert(Element::DetailLine(l));
    Ok(json!({"id": id}))
}

pub(super) fn linework(s: &mut Session, p: &Value) -> R {
    let c = "linework";
    only(c, p, &["view", "level", "id", "at", "style", "invisible", "remove"])?;
    let m = &s.model;
    let key = view_param(c, m, p, false)?;
    if m.plan_level(key).is_none() {
        return Err(bad(c, "Linework works in plans: give a level's plan or a plan view as `view`"));
    }
    let id = element_id(c, m, p.get("id").unwrap_or(&Value::Null))?;
    let at = point_req(c, p, "at")?;
    let (remove, invisible) = (flag(c, p, "remove")?, flag(c, p, "invisible")?);
    let style = name_param(c, p, "style")?;
    if let Some(st) = &style
        && !m.line_styles.contains_key(st)
    {
        let there: Vec<&str> = m.line_styles.keys().map(String::as_str).collect();
        return Err(bad(c, format!("there's no line style `{st}`{}", known_names(&there))));
    }
    if !remove && style.is_none() && !invisible {
        return Err(bad(c, "give `style`, a line style, or `invisible: true`; `remove: true` takes Linework off"));
    }
    let guid = m.guid(id);
    let source = m.plan_source(key);
    if remove {
        // The edge the element draws nearest `at`, and the Linework on that edge, no other: both faces of a thin wall lie
        // within reach of one pick, and the nearer may have none. Linework on no edge the element draws there (the edge
        // changed shape: a wall across a styled face cut it in two) is stale, and still styles what it overlaps. When the
        // nearest edge has none, the nearest stale entry within reach goes, so it can still be picked off; never one on
        // another edge that is drawn.
        let edges = render::edges_at(m, key, id, at, LINEWORK_REACH);
        let g =
            s.model_mut().elements.get_mut(source).and_then(graphics::graphics_mut).ok_or_else(|| bad(c, "that view has no graphics"))?;
        let before = g.linework.len();
        match edges.first() {
            Some(&(from, to)) if g.linework.iter().any(|l| l.element == guid && on_edge(l, from, to)) => {
                g.linework.retain(|l| !(l.element == guid && on_edge(l, from, to)));
            }
            _ => {
                let stale = |l: &&graphics::Linework| l.element == guid && !edges.iter().any(|&(from, to)| on_edge(l, from, to));
                let nearest = (g.linework.iter().enumerate().filter(|(_, l)| stale(l)))
                    .map(|(i, l)| (geom::dist_to_segment(at, l.from, l.to), i))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, i)) = nearest.filter(|(dist, _)| *dist <= LINEWORK_REACH) {
                    g.linework.remove(i);
                }
            }
        }
        return Ok(json!({"removed": before - g.linework.len()}));
    }
    let (from, to) = render::edge_at(m, key, id, at, LINEWORK_REACH).ok_or_else(|| {
        bad(c, format!("element {} draws no edge within {LINEWORK_REACH} mm of [{}, {}] in that view", m.shown(id), at.0, at.1))
    })?;
    let g = s.model_mut().elements.get_mut(source).and_then(graphics::graphics_mut).ok_or_else(|| bad(c, "that view has no graphics"))?;
    // The same edge again takes the newer style.
    g.linework.retain(|l| !(l.element == guid && on_edge(l, from, to)));
    g.linework.push(graphics::Linework { element: guid, from: micron(from), to: micron(to), style: if invisible { None } else { style } });
    Ok(json!({"from": [from.0, from.1], "to": [to.0, to.1]}))
}

/// How near an edge a Linework pick is taken, mm.
pub(super) const LINEWORK_REACH: f64 = 200.0;

/// Whether `l` lies on the edge from `from` to `to` that [`render::edge_at`] found. Its ends come out of a pixel view round the
/// pick, in f32, so another pick finds them a little off the micron-rounded ends `l` holds: a thousandth of a mm, and a part
/// in a million of how long the edge is (8 times what two f32 roundings leave). So an edge is the same within 0.05 mm and that.
pub(super) fn on_edge(l: &graphics::Linework, from: P2, to: P2) -> bool {
    let tol = 0.05 + 1e-6 * from.dist(to);
    l.from.dist(from) < tol && l.to.dist(to) < tol
}

pub(super) fn import_fill_patterns(s: &mut Session, p: &Value) -> R {
    let c = "import_fill_patterns";
    only(c, p, &["path", "text", "replace"])?;
    let replace = flag(c, p, "replace")?;
    // A PAT file's text is far longer than a name: `text` takes as much as a file does (`pat::read` refuses more).
    let text = match p.get("text") {
        Some(Value::String(t)) => Some(t.as_str()),
        Some(v) if !v.is_null() => return Err(bad(c, "`text` must be the text of a PAT file")),
        _ => None,
    };
    let read = match (string(c, p, "path")?, text) {
        (Some(path), None) => crate::pat::read_file(&PathBuf::from(path)),
        (None, Some(text)) => crate::pat::read(text),
        _ => return Err(bad(c, "give `path`, a PAT file, or its `text`")),
    }
    .map_err(|e| bad(c, e))?;
    let m = s.model_mut();
    // A hostile file may leave out thousands: the reply names the first few and counts them all.
    let (mut imported, mut left_out, mut count) = (Vec::new(), Vec::new(), read.left_out_count);
    for (name, pattern) in read.patterns {
        if m.fill_patterns.contains_key(&name) && !replace {
            count += 1;
            if left_out.len() < crate::pat::MAX_LEFT_OUT {
                left_out.push(json!({"name": name, "why": "the project has a pattern of that name"}));
            }
            continue;
        }
        m.fill_patterns.insert(name.clone(), pattern);
        imported.push(name);
    }
    let room = crate::pat::MAX_LEFT_OUT.saturating_sub(left_out.len());
    left_out.extend(read.left_out.into_iter().take(room).map(|(name, why)| json!({"name": name, "why": why})));
    Ok(json!({"imported": imported, "left_out": left_out, "left_out_count": count}))
}

pub(super) fn export_crosscheck(s: &mut Session, p: &Value) -> R {
    let c = "export_crosscheck";
    only(c, p, &["path"])?;
    let description = crate::crosscheck::describe(&s.model);
    match string(c, p, "path")? {
        Some(path) => {
            let text = serde_json::to_string_pretty(&description).map_err(|e| bad(c, e))?;
            crate::autosave::atomic_write(&PathBuf::from(&path), &text).map_err(|e| bad(c, e))?;
            Ok(json!({"path": path}))
        }
        None => Ok(json!({"description": description})),
    }
}

pub(super) fn compare_crosscheck(s: &mut Session, p: &Value) -> R {
    let c = "compare_crosscheck";
    only(c, p, &["path", "text"])?;
    // A table's text is far longer than a name: `text` takes as much as a file does (`crosscheck::read` refuses more).
    let text = match p.get("text") {
        Some(Value::String(t)) => Some(t.clone()),
        Some(v) if !v.is_null() => return Err(bad(c, "`text` must be the text of a table")),
        _ => None,
    };
    let text = match (string(c, p, "path")?, text) {
        (Some(path), None) => {
            let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{path}: {e}")))?.len();
            if size > crate::crosscheck::MAX_TEXT as u64 {
                return Err(bad(c, format!("{path} is over {} MB", crate::crosscheck::MAX_TEXT >> 20)));
            }
            std::fs::read_to_string(&path).map_err(|e| bad(c, format!("{path}: {e}")))?
        }
        (None, Some(text)) => text,
        _ => return Err(bad(c, "give `path`, a table's file, or its `text`")),
    };
    let theirs = crate::crosscheck::read(&text).map_err(|e| bad(c, e))?;
    Ok(crate::crosscheck::compare(&crate::crosscheck::ours(&s.model), &theirs).to_json(100))
}

pub(super) fn export_fill_patterns(s: &mut Session, p: &Value) -> R {
    let c = "export_fill_patterns";
    only(c, p, &["path", "names"])?;
    let m = &s.model;
    let names: Option<Vec<String>> = shaped(c, p, "names", "[name, …]")?;
    if let Some(missing) = names.iter().flatten().find(|n| !m.fill_patterns.contains_key(*n)) {
        return Err(bad(c, format!("there's no fill pattern `{missing}`")));
    }
    let chosen = m.fill_patterns.iter().filter(|(n, _)| names.as_ref().is_none_or(|w| w.contains(n)));
    let text = crate::pat::write(chosen);
    match string(c, p, "path")? {
        Some(path) => {
            crate::autosave::atomic_write(&PathBuf::from(&path), &text).map_err(|e| bad(c, e))?;
            Ok(json!({"path": path}))
        }
        None => Ok(json!({"text": text})),
    }
}

pub(super) fn fill_pattern(s: &mut Session, p: &Value) -> R {
    let c = "fill_pattern";
    only(c, p, &["name", "target", "lines", "drawn", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"patterns": s.model.fill_patterns}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.fill_patterns.remove(&name).is_none() {
            return Err(bad(c, format!("there's no fill pattern `{name}`")));
        }
        let uses = |t: &FilledRegionType| [&t.foreground, &t.background].into_iter().flatten().any(|n| *n == name);
        if let Some((user, _)) = m.region_types.iter().find(|(_, t)| uses(t)) {
            return Err(bad(c, format!("filled region type `{user}` fills with `{name}`; give it another first")));
        }
        let shows = |x: &crate::model::Material| x.fills().any(|n| *n == name);
        if let Some((user, _)) = m.materials.iter().find(|(_, x)| shows(x)) {
            return Err(bad(c, format!("material `{user}` shows `{name}`; give it another first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut pattern = match (m.fill_patterns.get(&name), absent(p.get("lines")) && absent(p.get("target"))) {
        (Some(was), _) => was.clone(),
        (None, false) => FillPattern::default(),
        (None, true) => {
            let there: Vec<&str> = m.fill_patterns.keys().map(String::as_str).collect();
            return Err(bad(c, format!("there's no fill pattern `{name}`; make one with `lines`{}", known_names(&there))));
        }
    };
    match p.get("drawn") {
        None => {}
        Some(Value::Null) => pattern.drawn = None,
        Some(v) => pattern.drawn = Some(v.as_f64().ok_or_else(|| bad(c, format!("`drawn` is a view's scale, a number, not {v}")))?),
    }
    let lines = shaped(c, p, "lines", "[{angle, spacing, origin?: [x, y], shift?, dashes?: [mm, -mm, …]}, …]")?;
    if let Some(t) = shaped::<Target>(c, p, "target", "drafting or model")? {
        pattern = if lines.is_none() { pattern.retargeted(t) } else { FillPattern { target: t, ..pattern } };
    }
    if let Some(lines) = lines {
        pattern.lines = lines;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.fill_patterns.contains_key(&to) {
                return Err(bad(c, format!("there's already a fill pattern `{to}`")));
            }
            m.fill_patterns.remove(&name);
            rename_entry(m, &LibKind::FillPattern, &name, &to);
            to
        }
        _ => name,
    };
    pattern.check(&name).map_err(|e| bad(c, e))?;
    if m.fill_patterns.get(&name) != Some(&pattern) {
        m.fill_patterns.insert(name.clone(), pattern.clone());
    }
    Ok(json!({"name": name, "pattern": pattern}))
}

pub(super) fn make_fill_pattern(s: &mut Session, p: &Value) -> R {
    let c = "make_fill_pattern";
    only(c, p, &["ids", "from", "to", "name", "target"])?;
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let (from, to) = (point_req(c, p, "from")?, point_req(c, p, "to")?);
    let Some(name) = name_param(c, p, "name")? else { return Err(bad(c, "`name` the new pattern's is required")) };
    if m.fill_patterns.contains_key(&name) {
        return Err(bad(c, format!("there's already a fill pattern `{name}`")));
    }
    let target = shaped::<Target>(c, p, "target", "drafting or model")?.unwrap_or(Target::Model);
    let made = crate::fills::make::from_lines(m, &ids, from, to).map_err(|e| bad(c, e))?;
    let pattern = made.as_target(target);
    pattern.check(&name).map_err(|e| bad(c, e))?;
    s.model_mut().fill_patterns.insert(name.clone(), pattern.clone());
    Ok(json!({"name": name, "pattern": pattern}))
}

pub(super) fn make_line_pattern(s: &mut Session, p: &Value) -> R {
    let c = "make_line_pattern";
    only(c, p, &["ids", "from", "to", "name"])?;
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let (from, to) = (point_req(c, p, "from")?, point_req(c, p, "to")?);
    let Some(name) = name_param(c, p, "name")? else { return Err(bad(c, "`name` the new pattern's is required")) };
    if name.eq_ignore_ascii_case(crate::lines::SOLID) {
        return Err(bad(c, format!("{} is a line with no pattern; name it another way", crate::lines::SOLID)));
    }
    if m.line_patterns.contains_key(&name) {
        return Err(bad(c, format!("there's already a line pattern `{name}`")));
    }
    let pattern = crate::lines::make::from_lines(m, &ids, from, to).map_err(|e| bad(c, e))?;
    s.model_mut().line_patterns.insert(name.clone(), pattern.clone());
    Ok(json!({"name": name, "pattern": pattern}))
}

pub(super) fn repeating_detail(s: &mut Session, p: &Value) -> R {
    let c = "repeating_detail";
    only(c, p, &["type", "start", "end", "spacing", "mirrored", "view", "level", "ceiling"])?;
    if flag(c, p, "ceiling")? {
        return Err(bad(c, crate::groups::NOT_IN_CEILING));
    }
    let m = &s.model;
    let type_name = name_param(c, p, "type")?.ok_or_else(|| bad(c, "`type`, the detail group to repeat, is required"))?;
    let (start, end) = (point_req(c, p, "start")?, point_req(c, p, "end")?);
    let spacing = num(c, p, "spacing")?.ok_or_else(|| bad(c, "`spacing`, mm from one group to the next, is required"))?;
    let view = m.guid(view_param(c, m, p, true)?);
    let r = crate::groups::RepeatingDetail { view, type_name, start, end, spacing, mirrored: flag(c, p, "mirrored")? };
    let count = r.places().map_or(0, |v| v.len());
    let id = s.model_mut().insert(Element::RepeatingDetail(r));
    Ok(json!({"id": id, "count": count}))
}

pub(super) fn filled_region_type(s: &mut Session, p: &Value) -> R {
    let c = "filled_region_type";
    only(c, p, &["name", "foreground", "foreground_color", "background", "background_color", "masking", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"types": s.model.region_types}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.region_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no filled region type `{name}`")));
        }
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::FilledRegion(r) if r.type_name == name)) {
            return Err(bad(c, format!("filled region {id} is of `{name}`; give it another type first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut t = m.region_types.get(&name).cloned().unwrap_or_default();
    let pattern = |key: &str| -> Result<Option<Option<String>>, String> {
        match p.get(key) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(n)) => Ok(Some(Some(n.trim().to_string()).filter(|n| !n.is_empty()))),
            Some(v) => Err(bad(c, format!("`{key}` is a fill pattern's name, or null for none, not {v}"))),
        }
    };
    if let Some(f) = pattern("foreground")? {
        t.foreground = f;
    }
    if let Some(b) = pattern("background")? {
        t.background = b;
    }
    for (key, slot) in [("foreground_color", &mut t.foreground_color), ("background_color", &mut t.background_color)] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            *slot = colour(v).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
        }
    }
    if !absent(p.get("masking")) {
        t.masking = flag(c, p, "masking")?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.region_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a filled region type `{to}`")));
            }
            m.region_types.remove(&name);
            rename_entry(m, &LibKind::FilledRegionType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name, &m.fill_patterns).map_err(|e| bad(c, e))?;
    if m.region_types.get(&name) != Some(&t) {
        m.region_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

pub(super) fn filled_region(s: &mut Session, p: &Value) -> R {
    let c = "filled_region";
    only(c, p, &["sketch", "view", "level", "ceiling", "type", "line_style"])?;
    let m = &s.model;
    let lines = sketch_param(c, p, "sketch", &[])?.ok_or_else(|| bad(c, "`sketch`, its outlines' lines, is required"))?;
    let profile = sketch::solve(&lines)
        .map_err(|e| bad(c, format!("the sketch doesn't close into loops: {}", sketch::say(&e, &sketch::namer(&lines)))))?;
    let view = view_param(c, m, p, true)?;
    // Solid Black, in the project's language or in English, or its first type.
    let type_name = match name_param(c, p, "type")? {
        Some(n) => n,
        None => crate::fills::default_region_type(&m.region_types, m.language)
            .cloned()
            .ok_or_else(|| bad(c, "the project has no filled region type; make one first"))?,
    };
    // Thin Lines unless told; null (or "Invisible") draws none.
    let line_style = match p.get("line_style") {
        None => crate::lines::default_style(&m.line_styles, m.language).cloned(),
        Some(Value::Null) => None,
        Some(Value::String(n)) if n.trim().eq_ignore_ascii_case("invisible") => None,
        Some(Value::String(n)) => Some(n.trim().to_string()),
        Some(v) => return Err(bad(c, format!("`line_style` is a line style's name, or null for invisible lines, not {v}"))),
    };
    let ceiling = ceiling_param(c, m, p, view)?;
    let r = FilledRegion {
        view: m.guid(view),
        ceiling,
        type_name,
        line_style,
        sketch: lines,
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
    };
    let id = s.model_mut().insert(Element::FilledRegion(r));
    Ok(json!({"id": id, "area_m2": m2(profile.area())}))
}

pub(super) fn line_weights(s: &mut Session, p: &Value) -> R {
    let c = "line_weights";
    let reset = match p.get("reset") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`reset` is true or false, not {v}"))),
    };
    let mutating = reset || !absent(p.get("model")) || !absent(p.get("annotation"));
    if mutating && s.model.standard_locked() {
        return Err(bad(c, standard_lock(&s.model, "line weights")));
    }
    if reset {
        if s.model.line_weights.is_some() {
            s.model_mut().line_weights = None;
        }
        s.model_mut().standard_line_weights_changed();
    } else if !absent(p.get("model")) || !absent(p.get("annotation")) {
        let mut lw = s.model.line_weights().into_owned();
        if let Some(v) = p.get("model").filter(|v| !v.is_null()) {
            lw.model = serde_json::from_value(v.clone())
                .map_err(|e| bad(c, format!("`model` is [{{scale, widths: [the 16 pens' widths, mm]}}, …]: {e}")))?;
        }
        if let Some(v) = p.get("annotation").filter(|v| !v.is_null()) {
            lw.annotation =
                serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`annotation` is the 16 pens' widths, mm: {e}")))?;
        }
        let lw = lw.sorted();
        lw.check().map_err(|e| bad(c, e))?;
        if s.model.line_weights.as_ref() != Some(&lw) {
            s.model_mut().line_weights = Some(lw);
            s.model_mut().standard_line_weights_changed();
        }
    }
    let m = &s.model;
    let lw = m.line_weights();
    let model: Vec<Value> =
        lw.model.iter().map(|col| json!({"scale": col.scale, "name": m.units.scale(col.scale), "widths": col.widths})).collect();
    Ok(json!({"model": model, "annotation": lw.annotation, "own": m.line_weights.is_some()}))
}

pub(super) fn object_styles(s: &mut Session, p: &Value) -> R {
    /// What a category is given: a pen or both.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Given {
        projection: Option<crate::pen::Pen>,
        cut: Option<crate::pen::Pen>,
    }
    let c = "object_styles";
    let reset = match p.get("reset") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`reset` is true or false, not {v}"))),
    };
    let given: Option<BTreeMap<String, Given>> = match p.get("categories").filter(|v| !v.is_null()) {
        Some(v) => Some(
            serde_json::from_value(v.clone())
                .map_err(|e| bad(c, format!("`categories` is {{category: {{projection?: pen, cut?: pen}}, …}}: {e}")))?,
        ),
        None => None,
    };
    if s.model.standard_locked() {
        if reset {
            return Err(bad(c, standard_lock(&s.model, "object styles")));
        }
        if let Some(given) = &given {
            let definition = s.model.standard_definition();
            if let Some(category) = given.keys().find(|category| definition.object_styles.contains_key(*category)) {
                return Err(bad(
                    c,
                    format!(
                        "the built-in standard `{}` owns the object style of `{category}`: change it in your own copy of the standard",
                        s.model.standard().short_name()
                    ),
                ));
            }
        }
    }
    if reset {
        if !s.model.object_styles.is_empty() {
            s.model_mut().object_styles.clear();
        }
        s.model_mut().standard_object_styles_reset();
    } else if let Some(given) = given {
        let touched: Vec<String> = given.keys().cloned().collect();
        let mut styles = s.model.object_styles.clone();
        // `component` first: the family categories given with it are given on top of it, in whatever order they came.
        let mut given: Vec<(String, Given)> = given.into_iter().collect();
        given.sort_by_key(|(cat, _)| cat != graphics::COMPONENT);
        for (cat, g) in given {
            crate::styles::known(&cat).map_err(|e| bad(c, e))?;
            let was = styles.get(&cat).copied().unwrap_or_else(|| crate::styles::inherited(&styles, &cat));
            let style = crate::styles::ObjectStyle { projection: g.projection.unwrap_or(was.projection), cut: g.cut.unwrap_or(was.cut) };
            style.check(&cat).map_err(|e| bad(c, e))?;
            // A category given what it starts with has nothing of its own to keep, unless `component` says another.
            if style == crate::styles::inherited(&styles, &cat) {
                styles.remove(&cat);
            } else {
                styles.insert(cat, style);
            }
        }
        if styles != s.model.object_styles {
            s.model_mut().object_styles = styles;
            let model = s.model_mut();
            for category in touched {
                let style = model.object_styles.get(&category).copied();
                model.standard_object_style_changed(&category, style);
            }
        }
    }
    let m = &s.model;
    let all: Vec<Value> = crate::graphics::MODEL
        .iter()
        .copied()
        .chain(crate::styles::model_subs())
        .chain(crate::graphics::CURTAIN_PARTS)
        .map(|cat| {
            let st = m.object_style(cat);
            json!({"category": cat, "projection": st.projection, "cut": st.cut, "own": m.object_styles.contains_key(cat)})
        })
        .collect();
    Ok(json!({"categories": all}))
}

pub(super) fn inspect(s: &mut Session, p: &Value) -> R {
    let c = "inspect";
    only(c, p, &["brief"])?;
    // `brief`: everything but the library, whose maps are most of the answer and are its size here instead. A
    // plugin pays for every byte of the answer in fuel, so a summary that needs no type or material asks for this.
    let brief = p.get("brief").and_then(Value::as_bool).unwrap_or(false);
    let m = &s.model;
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for e in m.elements.values() {
        *counts.entry(e.category()).or_default() += 1;
    }
    let levels: Vec<Value> = m.levels().iter().map(|(id, l)| json!({"id": id, "name": l.name, "elevation": l.elevation})).collect();
    let warnings = m.warnings();
    let circuits: Vec<Value> =
        m.elements.iter().filter(|(_, e)| matches!(e, Element::Circuit(_))).map(|(id, _)| element_json(m, *id)).collect();
    let panel_schedules: Vec<Value> =
        m.elements.iter().filter(|(_, e)| matches!(e, Element::PanelSchedule(_))).map(|(id, _)| element_json(m, *id)).collect();
    let mut out = json!({
        "name": m.name, "units": "mm", "project_units": m.units.name(), "room_area": m.room_area.name(), "language": m.language.code(), "standard": m.standard_code().unwrap_or("iso"), "custom": matches!(m.standard, Some(crate::standards::StandardRef::Custom(_))), "adopt_dimension_types": m.adopt_dimension_types, "path": s.path, "levels": levels,
        "counts": counts,
        "warnings": warnings,
        "circuits": circuits, "demand_factors": m.demand_factors, "panel_schedules": panel_schedules,
        "history": s.history(),
    });
    if brief {
        let types = m.types.wall.len()
            + m.types.floor.len()
            + m.types.toposolid.len()
            + m.types.door.len()
            + m.types.window.len()
            + m.types.column.len()
            + m.types.roof.len()
            + m.types.ceiling.len()
            + m.types.railing.len()
            + m.types.framing.len()
            + m.types.structural_column.len()
            + m.types.footing.len()
            + m.types.runs.values().map(BTreeMap::len).sum::<usize>();
        out["library"] = json!({
            "types": types, "materials": m.materials.len(), "families": m.families.len(),
            "parameters": m.parameters.len(), "images": m.images.len(),
        });
        return Ok(out);
    }
    out["types"] = json!(m.types);
    out["materials"] = json!(m.materials);
    out["images"] = images(m);
    out["families"] = families(m);
    out["parameters"] = json!(m.parameters);
    out["view_filters"] = json!(m.view_filters);
    out["view_templates"] = json!(m.view_templates);
    out["phases"] = json!(m.phases);
    out["phase_filters"] = json!(m.phase_filters);
    out["phase_overrides"] = json!(m.phase_overrides);
    out["option_sets"] = json!(m.option_sets);
    out["voltages"] = json!(m.voltages);
    out["distribution_systems"] = json!(m.distribution_systems);
    out["wire_types"] = json!(m.wire_types);
    Ok(out)
}

/// `v` as a number: one, or a number written as text (`"300"`, `"2.5"`).
pub(super) fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Whether `v` is a value a field holding `kind` can hold: text, a number, or yes or no.
pub(super) fn value_fits(kind: schedule::Kind, v: &Value) -> bool {
    match (kind, v) {
        (schedule::Kind::Text, Value::String(s)) => s.chars().count() <= MAX_TEXT,
        (schedule::Kind::YesNo, Value::Bool(_)) => true,
        (schedule::Kind::Text | schedule::Kind::YesNo, _) => false,
        (_, v) => number(v).is_some_and(|x| x.is_finite() && x.abs() <= MAX_COORD),
    }
}

/// Whether a field holding `held` is the value `wanted`, as a schedule compares them: text in any
/// case, numbers (or numbers written as text) equal, yes or no.
pub(super) fn holds(kind: schedule::Kind, held: &Value, wanted: &Value) -> bool {
    match (kind, wanted) {
        (schedule::Kind::Text, Value::String(s)) => held.as_str().is_some_and(|h| h.to_lowercase() == s.to_lowercase()),
        (schedule::Kind::YesNo, Value::Bool(b)) => held.as_bool() == Some(*b),
        (schedule::Kind::Text | schedule::Kind::YesNo, _) => false,
        _ => number(held).zip(number(wanted)).is_some_and(|(a, b)| a == b),
    }
}

pub(super) fn elements(s: &mut Session, p: &Value) -> R {
    let c = "elements";
    let m = &s.model;
    let cat = string(c, p, "category")?.map(|k| category(&k));
    let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    // The element whose hosted elements are wanted: what a door, a window, a component, a bar or a railing says is its host.
    let host = match p.get("host") {
        v if absent(v) => None,
        Some(v) => Some(element_id(c, m, v)?),
        None => None,
    };
    // The room whose components are wanted: those its volume holds, as the `room` an element's JSON shows.
    let room = match p.get("room") {
        v if absent(v) => None,
        Some(v) => Some(element_id(c, m, v)?),
        None => None,
    };
    if let Some(r) = room
        && !matches!(m.elements.get(r), Some(Element::Room(_)))
    {
        let what = m.elements.get(r).map_or("not an element", |e| e.category());
        return Err(bad(c, format!("`room` must name a room, and {r} is a {what}")));
    }
    let (limit, offset) = (count_opt(c, p, "limit", 500)?, count_opt(c, p, "offset", 0)?);
    // A field of a schedule of the category, and the value it holds.
    let field = string(c, p, "field")?.map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
    let value = match p.get("value") {
        None | Some(Value::Null) => None,
        Some(v @ (Value::String(_) | Value::Number(_) | Value::Bool(_))) => Some(v.clone()),
        Some(v) => return Err(bad(c, format!("`value` is a value as a field holds it, not {v}"))),
    };
    if value.is_some() && field.is_none() {
        return Err(bad(c, "`value` needs a `field`: the field whose value it is"));
    }
    let kinds: Option<(String, BTreeMap<String, schedule::Kind>)> = match &field {
        None => None,
        Some(name) => {
            let mut kinds = BTreeMap::new();
            if let Some(k) = &cat {
                match schedule::fields(m, k).into_iter().find(|(n, _)| n == name) {
                    Some((_, kind)) => {
                        kinds.insert(k.clone(), kind);
                    }
                    None => return Err(bad(c, format!("a {k} has no field `{name}`"))),
                }
            } else {
                for k in schedule::all_categories() {
                    if let Some((_, kind)) = schedule::fields(m, k).into_iter().find(|(n, _)| n == name) {
                        kinds.insert(k.to_string(), kind);
                    }
                }
                if kinds.is_empty() {
                    return Err(bad(c, format!("no category has a field `{name}`")));
                }
            }
            Some((name.clone(), kinds))
        }
    };
    if let (Some((name, kinds)), Some(v)) = (&kinds, &value)
        && !kinds.values().any(|k| value_fits(*k, v))
    {
        let mut kind_names: Vec<&str> = kinds.values().map(|k| schedule::holding(*k)).collect();
        kind_names.sort_unstable();
        kind_names.dedup();
        return Err(bad(c, format!("`{name}` holds {}, and `value` must be one: {v}", kind_names.join(" or "))));
    }
    let search_bounds = match p.get("bounds") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let convert = || {
                let [low, high] = v.as_array()?.as_slice() else { return None };
                let (low, high) = (point3(low)?, point3(high)?);
                (0..3).all(|k| low[k] <= high[k]).then_some([low, high])
            };
            Some(convert().ok_or_else(|| bad(c, "bounds must be [[min x, y, z], [max x, y, z]] in internal millimetres with min <= max"))?)
        }
    };
    let rooms = crate::rooms::Rooms::new(m);
    let mut hits: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| cat.as_deref().is_none_or(|k| e.category() == k))
        .filter(|(_, e)| level.is_none_or(|l| m.level_of(e) == Some(l)))
        .filter(|(id, _)| host.is_none_or(|h| m.host_of(*id) == Some(h)))
        .filter(|(_, e)| room.is_none_or(|r| matches!(e, Element::Component(c) if rooms.component(c) == Some(r))))
        .filter(|(id, e)| match &kinds {
            None => true,
            Some((name, kinds)) => kinds.get(e.category()).is_some_and(|kind| {
                let held = schedule::field_value_with(m, **id, name, &rooms);
                let empty = held.as_ref().is_none_or(|(_, v)| v.is_null() || v.as_str() == Some(""));
                match &value {
                    None => !empty,
                    Some(wanted) => match &held {
                        Some((_, v)) => holds(*kind, v, wanted),
                        None => wanted.as_str() == Some(""),
                    },
                }
            }),
        })
        .map(|(id, _)| *id)
        .collect();
    let mut without_3d_bounds = 0;
    if let Some([min, max]) = search_bounds {
        let boxes = view3d::bounds_among(m, &hits.iter().copied().collect());
        hits.retain(|id| {
            let Some([lo, hi]) = boxes.get(id) else {
                without_3d_bounds += 1;
                return false;
            };
            (0..3).all(|k| lo[k] <= max[k] && min[k] <= hi[k])
        });
    }
    let page: Vec<Value> = hits.iter().skip(offset).take(limit).map(|id| element_json_with(m, *id, &rooms)).collect();
    let mut result = json!({"count": hits.len(), "returned": page.len(), "elements": page});
    if search_bounds.is_some() {
        result["without_3d_bounds"] = json!(without_3d_bounds);
    }
    Ok(result)
}

pub(super) fn adaptive_evaluate(s: &mut Session, p: &Value) -> R {
    let id = element_id("adaptive_evaluate", &s.model, p.get("id").ok_or("adaptive_evaluate: id required")?)?;
    let Some(Element::Component(c)) = s.model.elements.get(id) else { return Err("adaptive_evaluate: id must name a component".into()) };
    let report = s.model.component_adaptive_evaluation(c)?;
    Ok(
        json!({"family":s.model.families[&c.family],"definition":s.model.families[&c.family].adaptive,"placement":report.placement,"parameters":c.params,"type":c.type_name,"evaluation":report}),
    )
}

pub(super) fn adaptive_capture(s: &mut Session, p: &Value) -> R {
    let sources = p.get("sources").and_then(Value::as_array).ok_or("adaptive_capture: sources array required")?;
    if sources.is_empty() || sources.len() > 1024 {
        return Err("adaptive_capture: expected 1 to 1024 ordered sources".into());
    }
    let mut placement =
        crate::adaptive::Placement { context: "Captured project host frames (world coordinates)".into(), ..Default::default() };
    for (index, source) in sources.iter().enumerate() {
        let id = element_id("adaptive_capture", &s.model, source.get("id").ok_or("adaptive_capture: source id required")?)?;
        let Some(Element::Component(c)) = s.model.elements.get(id) else {
            return Err(format!("adaptive_capture: {id} is not a component"));
        };
        let host: crate::adaptive::Host =
            serde_json::from_value(source.get("host").cloned().ok_or("adaptive_capture: explicit host required")?)
                .map_err(|e| e.to_string())?;
        let local = s.model.component_adaptive_evaluation(c)?.host_frame(&host)?;
        let frame = local.from_local(s.model.component_axes(c)?, c.mirrored)?;
        let number = index as u32 + 1;
        placement.frames.insert(number, frame);
        placement.bindings.insert(number, crate::adaptive::ContextHost { component: s.model.guid(id), host });
    }
    Ok(json!(placement))
}
pub(super) fn adaptive_move(s: &mut Session, p: &Value) -> R {
    let c = "adaptive_move";
    let id = element_id(c, &s.model, p.get("id").ok_or("adaptive_move: id required")?)?;
    let number = p
        .get("number")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or("adaptive_move: number, an adaptive point's (1, 2, …), required")?;
    let to: [f64; 3] = serde_json::from_value(p.get("to").cloned().unwrap_or(Value::Null)).map_err(|_| bad(c, "`to` is [x, y, z]"))?;
    let Some(Element::Component(comp)) = s.model.elements.get(id) else { return Err(bad(c, format!("{id} is not a component"))) };
    let placement = s.model.adaptive_placement(comp).ok_or_else(|| bad(c, format!("{id} is not of an adaptive family")))?;
    let (axes, mirrored) = (s.model.component_axes(comp)?, comp.mirrored);
    let local = placement.frames.get(&number).ok_or_else(|| bad(c, format!("{id} has no adaptive point {number}")))?;
    let world = crate::adaptive::Frame { origin: to, ..local.from_local(axes, mirrored)? };
    let mut next = placement;
    next.frames.insert(number, world.into_local(axes, mirrored).map_err(|e| bad(c, e))?);
    if let Some(Element::Component(comp)) = s.model_mut().elements.get_mut(id) {
        comp.adaptive = Some(next);
    }
    Ok(json!({"id": id}))
}

pub(super) fn adaptive_place(s: &mut Session, p: &Value) -> R {
    let placements = p.get("placements").and_then(Value::as_array).ok_or("adaptive_place: placements array required")?;
    if placements.is_empty() || placements.len() > 1000 {
        return Err("adaptive_place: expected 1 to 1000 placements".into());
    }
    let family = string("adaptive_place", p, "family")?.ok_or("adaptive_place: family required")?;
    if s.model.families.get(&family).and_then(|f| f.adaptive.as_ref()).is_none() {
        return Err("adaptive_place: family must be adaptive".into());
    }
    let mut ids = Vec::new();
    for placement in placements {
        let mut args = placement.clone();
        if !args.is_object() {
            return Err("adaptive_place: each placement is an object".into());
        }
        args["family"] = json!(family);
        if let Some(t) = p.get("type") {
            args["type"] = t.clone();
        }
        let world: crate::adaptive::Placement = match args.get("adaptive") {
            Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| format!("adaptive_place: adaptive: {e}"))?,
            _ => return Err("adaptive_place: each instance needs explicit adaptive frames".into()),
        };
        let Some(first) = world.frames.values().next() else { return Err("adaptive_place: adaptive frames are empty".into()) };
        if args.get("at").is_none_or(Value::is_null) {
            args["at"] = json!([first.origin[0], first.origin[1]]);
        }
        let id = work_plane::component(s, &args)?["id"].clone();
        let Some(Element::Component(c)) = id.as_u64().and_then(|n| s.model.elements.get(n)) else {
            return Err("adaptive_place: the instance was not made".into());
        };
        // The frames are the project's, as `adaptive_capture` gives them: the instance holds them in its own axes.
        let local = world.into_local(s.model.component_axes(c)?, c.mirrored).map_err(|e| format!("adaptive_place: {e}"))?;
        if let Some(Element::Component(c)) = id.as_u64().and_then(|n| s.model_mut().elements.get_mut(n)) {
            c.adaptive = Some(local);
        }
        ids.push(id);
    }
    Ok(json!({"ids":ids}))
}
