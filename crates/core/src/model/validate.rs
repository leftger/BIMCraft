#[allow(unused_imports)]
use super::*;

impl Model {
    /// [`Model::check`] of this model, which a command made of `before`, a model that passed it: the elements the command
    /// added, changed or removed are checked again, with the walls they might join, what points at any of those (and what
    /// points at that, on), and the other openings in the walls their openings are in. The rest are as they were. The same
    /// answer as `check`, which it is where what changed reaches what the whole project shares (a level, a grid, a link, a
    /// name every element of a kind keeps apart, a setting or a type) or isn't known. A view, a sheet or a viewport is
    /// checked with the whole drawing set.
    pub fn check_changed(&self, before: &Model) -> Result<(), String> {
        let Changed::Ids(changed) = self.changed_since(before) else { return self.check_all() };
        // Circuits are held to each other, their boards and their devices, so all of them are checked, as `check` does before
        // the elements.
        crate::electrical::check_circuits(self)?;
        crate::electrical::check_demand_factors(self)?;
        // A section's or an elevation's number is unique among its kind, so a change to either is held to all of them; the
        // pass reads numbers only, not the whole model.
        if changed.iter().any(|id| {
            matches!(self.elements.get(id), Some(Element::Section(_) | Element::Elevation(_)))
                || matches!(before.elements.get(id), Some(Element::Section(_) | Element::Elevation(_)))
        }) {
            self.check_section_numbers()?;
        }
        let shared = |e: &Element| {
            matches!(
                e,
                Element::Level(_)
                    | Element::Grid(_)
                    | Element::Link(_)
                    | Element::DetailGroup(_)
                    | Element::ModelGroup(_)
                    | Element::RepeatingDetail(_)
                    | Element::Mass(_)
                    | Element::PointCloud(_)
                    | Element::CadImport(_)
                    | Element::Image(_)
                    // One a project: a second is seen only beside the first.
                    | Element::ProjectInfo(_)
            )
        };
        // What changed, as GUIDs, and the plan boxes the walls among it took up, before and now.
        let mut frontier: BTreeSet<Guid> = BTreeSet::new();
        // Each with the heights it spans: walls join only walls they overlap in height (`walls::stacked`).
        let mut boxes: Vec<([f64; 4], f64, f64)> = Vec::new();
        for &id in &changed {
            for m in [self, before] {
                let Some(e) = m.elements.get(id) else { continue };
                if shared(e) {
                    return self.check_all();
                }
                frontier.extend(m.elements.guid(id));
                // A wall of no usable extent may meet any: the check says what is wrong with it.
                if let Element::Wall(w) = e {
                    let Some(b) = walls::reach(m, w) else { return self.check_all() };
                    boxes.push((b, m.base_z(w), m.top_z(w)));
                }
            }
        }
        let meet = |a: &[f64; 4], b: &[f64; 4]| a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3];
        let mut affected: BTreeSet<Id> = changed.iter().copied().filter(|id| self.elements.contains_key(*id)).collect();
        let lookup = self.lookup();
        // The walls they might join, and what points at what changed, on until nothing more does.
        if !boxes.is_empty() {
            // A wall's body lies within its type's thickness of its location line: the walls whose lines come that near.
            let grow = self.types.wall.values().map(|t| t.thickness.abs()).fold(0.0, f64::max) + 2.0 * TOL;
            let near = lookup.walls_near_at(&boxes, grow);
            for id in near {
                if let Some(w) = self.wall(id)
                    && match walls::reach(self, w) {
                        None => true,
                        Some(b) => {
                            let near: Vec<_> = boxes.iter().filter(|(c, _, _)| meet(&b, c)).collect();
                            !near.is_empty() && {
                                let (bottom, top) = (self.base_z(w), self.top_z(w));
                                near.iter().any(|(_, lo, hi)| bottom < *hi && *lo < top)
                            }
                        }
                    }
                    && affected.insert(id)
                {
                    frontier.extend(self.elements.guid(id));
                }
            }
        }
        while !frontier.is_empty() {
            let mut next = BTreeSet::new();
            for g in &frontier {
                for id in lookup.referrers(g) {
                    if affected.insert(id) {
                        next.extend(self.elements.guid(id));
                    }
                }
            }
            frontier = next;
        }
        // The openings in the walls their openings are in: they're kept apart along a wall.
        let hosts: BTreeSet<Guid> = affected
            .iter()
            .filter_map(|id| match self.elements.get(*id) {
                Some(Element::Door(o) | Element::Window(o)) => Some(o.host),
                _ => None,
            })
            .collect();
        for host in &hosts {
            for id in lookup.referrers(host) {
                if matches!(self.elements.get(id), Some(Element::Door(o) | Element::Window(o)) if o.host == *host) {
                    affected.insert(id);
                }
            }
        }
        // The walls in the cells of the curtain walls their cell walls are in: one to a cell.
        let curtains: BTreeSet<Guid> = affected.iter().filter_map(|id| self.wall(*id)?.panel_of.map(|p| p.host)).collect();
        for host in &curtains {
            affected.extend(lookup.referrers(host).filter(|id| self.wall(*id).is_some_and(|w| w.panel_of.is_some())));
        }
        // A view, a sheet or a viewport: the drawing set's names, numbers and places are kept apart, so all of it is
        // checked, with the levels whose names the views' keep apart from theirs.
        let drawing_set = |e: &Element| crate::derived::DRAWING_SET.contains(&e.category());
        let mut t = Tally::default();
        if changed.iter().any(|id| [self, before].iter().any(|m| m.elements.get(*id).is_some_and(drawing_set))) {
            for cat in crate::derived::DRAWING_SET {
                affected.extend(lookup.rare(cat));
            }
            // The levels are as they were (a changed one checks everything): their names, which no view's may be.
            for id in lookup.levels() {
                if let Some(Element::Level(l)) = self.elements.get(id) {
                    t.level_names.insert(l.name.as_str());
                }
            }
        }
        for &id in &affected {
            let Some(e) = self.elements.get(id) else { continue };
            if shared(e) {
                return self.check_all();
            }
            self.check_element(id, e, &mut t)?;
        }
        self.check_shared(&t)?;
        self.check_ids_of(affected.iter().filter_map(|id| Some((*id, self.elements.get(*id)?))), self.library_in_step_since(before))
    }

    /// [`Model::check`], where [`Model::check_changed`] can't tell what an edit reaches; tests count how often.
    pub(super) fn check_all(&self) -> Result<(), String> {
        #[cfg(test)]
        FALLBACKS.with(|n| n.set(n.get() + 1));
        self.check()
    }

    /// What [`Model::check`] asks of element `id`, `e`, keeping in `t` what it must hold in common with the others.
    /// An imported shape ([`ImportedShape`]) within its caps, its corners numbers within [`MAX_COORD`] of the origin, its materials
    /// the library's.
    pub(super) fn check_imported(&self, who: &str, s: &ImportedShape) -> Result<(), String> {
        let triangles: usize = s.parts.iter().map(|p| p.tris.len()).sum();
        if s.parts.len() > MAX_IMPORTED_PARTS || triangles > MAX_IMPORTED_TRIANGLES {
            return Err(format!(
                "{who}: its imported shape has {} parts of {triangles} triangles; one has at most {MAX_IMPORTED_PARTS} of \
                 {MAX_IMPORTED_TRIANGLES}",
                s.parts.len()
            ));
        }
        if s.parts.iter().flat_map(|p| p.tris.iter()).flatten().flatten().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
            return Err(format!("{who}: a corner of its imported shape is not a number within 1000 km of the origin"));
        }
        if let Some(p) = s.parts.iter().find(|p| !p.material.is_empty() && !self.materials.contains_key(&p.material)) {
            return Err(format!("{who}: its imported shape's material `{}` isn't in the library; add it with `material`", p.material));
        }
        Ok(())
    }

    pub(super) fn check_element<'a>(&'a self, id: Id, e: &'a Element, t: &mut Tally<'a>) -> Result<(), String> {
        let Tally {
            level_names,
            grid_names,
            link_names,
            view_names,
            twins,
            sheet_numbers,
            placed,
            detail_numbers,
            spans,
            members_placed,
            shapes,
            project_info,
            grouped,
            panel_cells,
        } = t;
        let who = format!("{} {id}", e.category());
        if let Some(s) = e.imported() {
            self.check_imported(&who, s)?;
        } else if e.run().is_some_and(|r| r.imported.is_some()) {
            return Err(format!("{who} carries an imported shape, which only a beam, a pipe, a duct or a cable tray among the runs may"));
        }
        crate::curtain::check_element(self, id, e, panel_cells)?;
        if let Some(u) = crate::underlay::of_element(e) {
            crate::underlay::check(self, id, u)?;
        }
        if Self::annotation_ceiling(e)
            && !self.annotation_plan(e).is_some_and(|v| matches!(self.elements.get(v), Some(Element::Level(_) | Element::PlanView(_))))
        {
            return Err(format!("{who}: it is in a ceiling plan, which only a level's plan or a plan view has; leave `ceiling` off"));
        }
        let level_ok = |l: Guid| self.level(l).map(|_| ()).ok_or(format!("{who}: level {} doesn't exist", self.shown(l)));
        // A view annotation is drawn in: a plan, a section or an elevation, or with `sheets`, a sheet.
        let view_ok = |v: Guid, sheets: bool| match self.elements.get(v) {
            Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_) | Element::DetailView(_)) => Ok(()),
            Some(Element::Sheet(_)) if sheets => Ok(()),
            Some(other) => Err(format!(
                "{who}: {} {} isn't a plan, a section, an elevation{}",
                other.category(),
                self.shown(v),
                if sheets { " or a sheet" } else { "" }
            )),
            None => Err(format!("{who}: view {v} doesn't exist")),
        };
        // Its values of the project's parameters, each one of its category's, of its kind; a
        // component's family's are its family's to check.
        for (k, v) in e.params().into_iter().flatten() {
            // Its phases and its design option are values it holds under names no parameter may take.
            if let Some(checked) = phasing::check_value(self, &who, k, v) {
                checked?;
                continue;
            }
            if let Some(checked) = crate::paint::check_value(self, &who, k, v, e) {
                checked?;
                continue;
            }
            if let Some(checked) = crate::massing::check_value(self, &who, k, v, e) {
                checked?;
                continue;
            }
            if e.family().and_then(|(f, _)| self.families.get(f)).is_some_and(|f| f.parameters.iter().any(|p| p.name == *k)) {
                continue;
            }
            let p = self
                .parameters
                .get(k)
                .filter(|p| p.categories.iter().any(|c| c == e.category()))
                .ok_or_else(|| format!("{who}: `{k}` isn't a parameter of {}s; add it with `parameter`", e.category()))?;
            if p.scope == Scope::Type {
                return Err(format!("{who}: `{k}` is a type parameter: its value is the type's, set with `type_parameter`"));
            }
            if !p.holds(v) {
                let what = match p.kind {
                    ParameterKind::Text => "text",
                    ParameterKind::Number => "a number",
                    ParameterKind::Length => "a length",
                    ParameterKind::YesNo => "yes or no",
                    ParameterKind::Integer => "a whole number",
                    ParameterKind::Area => "an area",
                    ParameterKind::Volume => "a volume",
                    ParameterKind::Angle => "an angle",
                };
                return Err(format!("{who}: `{k}` holds {what}, not {v}"));
            }
        }
        phasing::check_order(self, &who, e)?;
        match e {
            Element::RefPlane(p) => {
                p.check(&who)?;
                // A name is one plane's: there are few planes, so the others are looked at here.
                if !p.name.is_empty() {
                    let lookup = self.lookup();
                    let twin = lookup
                        .rare("refplane")
                        .find(|other| *other != id && matches!(self.elements.get(*other), Some(Element::RefPlane(o)) if o.name == p.name));
                    if let Some(other) = twin {
                        // Named by both, the same whichever is checked first.
                        let (a, b) = (id.min(other), id.max(other));
                        return Err(format!("reference planes {a} and {b} are both named `{}`; a name is one plane's", p.name));
                    }
                }
            }
            // Its rules are held between circuits, boards and devices, in one place: `electrical::check_circuits`.
            Element::Circuit(_) => {}
            Element::PanelSchedule(ps) => {
                crate::panel_schedule::check(self, &who, ps)?;
                if !view_names.insert(ps.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", ps.name));
                }
            }
            Element::RebarDetail(rd) => {
                crate::rebar_detail::check(self, &who, rd)?;
                if !view_names.insert(rd.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", rd.name));
                }
            }
            Element::Level(l) => {
                text(&who, "name", &l.name)?;
                coord(&format!("{who} elevation"), l.elevation)?;
                coord(&format!("{who} computation height"), l.computation_height)?;
                if !level_names.insert(l.name.as_str()) {
                    return Err(format!("{who}: another level is already named `{}`", l.name));
                }
                if let Some(t) = &l.type_name
                    && !self.level_types.contains_key(t)
                {
                    let there: Vec<&str> = self.level_types.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no level type `{t}` (there are: {})", there.join(", ")));
                }
                if self.adopt_dimension_types
                    && let Some(wanted) = self.adopted_level_type_name()
                {
                    let actual = l.type_name.as_deref().unwrap_or("none");
                    let holds = match &l.type_name {
                        Some(t) => t == &wanted,
                        None => crate::elevation_types::default_level_type(&self.level_types) == Some(&wanted),
                    };
                    if !holds {
                        return Err(self.adopted_annotation_error(&who, "level type", actual, &wanted));
                    }
                }
                range_ok(&who, &l.view_range)?;
                self.check_range(&who, id)?;
                if let Some([a, b]) = l.crop {
                    crop(&who, a, b)?;
                }
                if let Some([a, b]) = l.extent {
                    point(&format!("{who} extent"), a)?;
                    point(&format!("{who} extent"), b)?;
                    if !(a.0 < b.0 - TOL && a.1 < b.1 - TOL) {
                        return Err(format!("{who}: its extent runs from its south-west corner to its north-east one"));
                    }
                }
                l.graphics.check(self).map_err(|e| format!("{who}: {e}"))?;
            }
            Element::Grid(g) => {
                text(&who, "name", &g.name)?;
                line(&who, g.start, g.end)?;
                if g.type_name.is_empty() {
                    return Err(format!("{who}: it has no type; give it one of the project's grid types"));
                }
                if !self.grid_types.contains_key(&g.type_name) {
                    let there: Vec<&str> = self.grid_types.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no grid type `{}` (there are: {})", g.type_name, there.join(", ")));
                }
                if !grid_names.insert(g.name.as_str()) {
                    return Err(format!("{who}: another grid is already named `{}`", g.name));
                }
            }
            Element::PropertyLine(pl) => {
                level_ok(pl.level)?;
                boundary(&who, &pl.points)?;
                text(&who, "name", &pl.name)?;
                if pl.name.trim().is_empty() {
                    return Err(format!("{who}: a property line needs a name"));
                }
                crate::site::check(&who, &pl.points)?;
            }
            Element::Toposolid(t) => {
                point(&format!("{who} pattern origin"), t.pattern_origin)?;
                coord(&format!("{who} pattern angle"), t.pattern_angle)?;
                level_ok(t.level)?;
                known(&who, &t.type_name, &self.types.toposolid)?;
                boundary(&who, &t.boundary)?;
                crate::site::check(&who, &t.boundary)?;
                text(&who, "name", &t.name)?;
                coord(&format!("{who} offset"), t.offset)?;
                coord(&format!("{who} interval"), t.interval)?;
                coord(&format!("{who} thickness"), self.toposolid_thickness(t))?;
                if t.interval != 0.0 && t.interval < MIN_CONTOUR_INTERVAL {
                    return Err(format!(
                        "{who}: its contour interval is {} mm: it must be 0, or at least {MIN_CONTOUR_INTERVAL} mm",
                        t.interval
                    ));
                }
                shape_ok(&who, &self.toposolid_as_floor(t), None)?;
            }
            Element::RoomSeparator(rs) => {
                level_ok(rs.level)?;
                line(&who, rs.start, rs.end)?;
            }
            Element::Rebar(rb) => {
                level_ok(rb.level)?;
                text(&who, "grade", &rb.grade)?;
                text(&who, "layer", &rb.layer)?;
                if rb.grade.trim().is_empty() {
                    return Err(format!("{who}: a bar needs a steel grade"));
                }
                let (thin, thick) = crate::rebar::DIAMETERS;
                if !(thin..=thick).contains(&rb.diameter) {
                    return Err(format!("{who}: diameter {} mm isn't between {thin} and {thick} mm", rb.diameter));
                }
                if !(2..=MAX_POINTS).contains(&rb.path.len()) {
                    return Err(format!("{who}: a path needs 2 to {MAX_POINTS} points"));
                }
                if rb.path.iter().flatten().any(|c| !(c.is_finite() && c.abs() <= MAX_COORD)) {
                    return Err(format!("{who}: a point of its path is not finite or reaches past {MAX_COORD} mm"));
                }
                if crate::rebar::length(&rb.path) <= TOL {
                    return Err(format!("{who}: its path has no length"));
                }
                if let Some(h) = rb.host {
                    match self.elements.get(h) {
                        Some(
                            Element::Beam(_)
                            | Element::StripFooting(_)
                            | Element::Column(_)
                            | Element::StructuralColumn(_)
                            | Element::Footing(_)
                            | Element::Floor(_),
                        ) => {}
                        Some(other) => {
                            return Err(format!(
                                "{who}: {} {} is no host for bars; a beam, a column, a footing or a floor is",
                                other.category(),
                                self.shown(h)
                            ));
                        }
                        None => return Err(format!("{who}: host {h} doesn't exist")),
                    }
                }
            }
            Element::Wall(w) => {
                known(&who, &w.type_name, &self.types.wall)?;
                level_ok(w.level)?;
                line(&who, w.start, w.end)?;
                coord(&format!("{who} base_offset"), w.base_offset)?;
                // An arc within reach: all of its circle inside the model's limits.
                let axis = walls::Axis::of(w);
                let reach = axis.centre().zip(axis.radius()).is_none_or(|(c, r)| c.0.abs().max(c.1.abs()) + r <= MAX_COORD);
                if !(w.arc.is_finite() && w.arc.abs() < 360.0 && reach) {
                    return Err(format!("{who}: arc {}° isn't between -360° and 360°, reaching no farther than 1000 km", w.arc));
                }
                for (what, at) in [("attach_top", w.attach_top), ("attach_base", w.attach_base)] {
                    if let Some(a) = at
                        && !matches!(self.elements.get(a), Some(Element::Roof(_) | Element::Floor(_)))
                    {
                        return Err(format!("{who}: {what} {} isn't a roof or a floor", self.shown(a)));
                    }
                }
                match w.top_level {
                    Some(t) => level_ok(t)?,
                    None => size(&format!("{who} height"), w.height)?,
                }
                coord(&format!("{who} top offset"), w.top_offset)?;
                if !(w.slant.is_finite() && w.slant.abs() <= walls::MAX_SLANT) {
                    return Err(format!("{who}: slant {}° isn't between -{max}° and {max}° from upright", w.slant, max = walls::MAX_SLANT));
                }
                if let Some(outer) = w.profile.first() {
                    // A curtain wall's profile and what it's attached to make one region its grid fills, so it may have both.
                    let curtain = crate::curtain::pattern(self, w).is_some();
                    let why = if w.arc != 0.0 {
                        Some("a curved wall's")
                    } else if w.slant != 0.0 {
                        Some("a slanted wall's")
                    } else if !curtain && (w.attach_top.is_some() || w.attach_base.is_some()) {
                        Some("an attached wall's")
                    } else if w.panel_of.is_some() {
                        Some("a wall in a curtain wall's cell's")
                    } else {
                        None
                    };
                    if let Some(why) = why {
                        return Err(format!(
                            "{who}: {why} shape can't be edited; reset its profile (`modify {{id, profile: []}}`) or make it straight, upright and unattached first"
                        ));
                    }
                    if w.profile.len() > MAX_POINTS || w.profile.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
                        return Err(format!("{who}: a profile has at most {MAX_POINTS} points"));
                    }
                    boundary(&format!("{who} profile"), outer)?;
                    openings(&format!("{who} profile"), outer, &w.profile[1..])?;
                    let length = w.start.dist(w.end);
                    let low = outer.iter().map(|q| q.1).fold(f64::INFINITY, f64::min);
                    let (s0, s1) = outer.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| (a.min(q.0), b.max(q.0)));
                    if (s0.abs() > TOL) || ((s1 - length).abs() > TOL) {
                        return Err(format!(
                            "{who}: its profile runs from {s0:.0} to {s1:.0} mm along it, but must run between both its ends (0 and {length:.0} mm), as its joins and its length are its location line's"
                        ));
                    }
                    // Its outline mustn't cross itself.
                    let edges: Vec<(P2, P2)> = geom::ring_edges(outer).collect();
                    let n = edges.len();
                    for i in 0..n {
                        for j in i + 2..n {
                            if (i == 0 && j == n - 1) || geom::crossing(edges[i].0, edges[i].1, edges[j].0, edges[j].1).is_none() {
                                continue;
                            }
                            return Err(format!("{who}: its profile crosses itself (edges {i} and {j})"));
                        }
                    }
                    if low.abs() > TOL {
                        return Err(format!(
                            "{who}: its profile's lowest point is {low:.0} mm up from its base; it must start at its base (0), as its doors' sills are measured from there; move the wall's base offset instead"
                        ));
                    }
                }
                let (base, top) = (self.base_z(w), self.top_z(w));
                if top <= base + TOL {
                    let (tall, short) = ((top - base).round() + 0.0, (base - top).round() + 0.0);
                    return Err(format!(
                        "{who}: its top ({top:.0} mm) must be above its base ({base:.0} mm); it comes out {tall} mm tall, so raise its top constraint, top offset or height by more than {short} mm"
                    ));
                }
                // A wall of a framed type that can't be framed (curved, too long) isn't: `framing` says why.
                crate::framing::edit::check(&w.framing_edits).map_err(|e| format!("{who}: {e}"))?;
            }
            Element::Floor(f) => {
                point(&format!("{who} pattern origin"), f.pattern_origin)?;
                coord(&format!("{who} pattern angle"), f.pattern_angle)?;
                known(&who, &f.type_name, &self.types.floor)?;
                level_ok(f.level)?;
                boundary(&who, &f.boundary)?;
                openings(&who, &f.boundary, &f.openings)?;
                crate::sketch::check(&who, e.sketch().map_or(&[][..], Vec::as_slice))?;
                coord(&format!("{who} offset"), f.offset)?;
                if !(f.slope.is_finite() && f.slope.abs() <= MAX_SLOPE) {
                    return Err(format!("{who}: slope {}° isn't between -{MAX_SLOPE}° and {MAX_SLOPE}°", f.slope));
                }
                match f.arrow {
                    Some([tail, head]) => line(&format!("{who} arrow"), tail, head)?,
                    None if f.slope != 0.0 => {
                        return Err(format!(
                            "{who}: a sloped floor needs a slope arrow, from where its top is at its offset toward where it rises"
                        ));
                    }
                    None => {}
                }
                shape_ok(&who, f, Variable::of(self.type_layers("floor", &f.type_name)))?;
                crate::framing::floor::check(self, f).map_err(|e| format!("{who}: {e}"))?;
            }
            Element::Ceiling(c) => {
                known(&who, &c.type_name, &self.types.ceiling)?;
                level_ok(c.level)?;
                boundary(&who, &c.boundary)?;
                openings(&who, &c.boundary, &c.openings)?;
                crate::sketch::check(&who, e.sketch().map_or(&[][..], Vec::as_slice))?;
                coord(&format!("{who} offset"), c.offset)?;
            }
            Element::Shaft(sh) => {
                level_ok(sh.level)?;
                boundary(&who, &sh.boundary)?;
                openings(&who, &sh.boundary, &sh.openings)?;
                coord(&format!("{who} base_offset"), sh.base_offset)?;
                crate::sketch::check(&who, e.sketch().map_or(&[][..], Vec::as_slice))?;
                match sh.top_level {
                    Some(t) => level_ok(t)?,
                    None => size(&format!("{who} height"), sh.height)?,
                }
                let (bottom, top) = self.span(sh.level, sh.base_offset, sh.top_level, sh.height);
                if top <= bottom + TOL {
                    return Err(format!("{who}: its top must be above its base"));
                }
            }
            Element::Mass(ms) => {
                level_ok(ms.level)?;
                boundary(&who, &ms.boundary)?;
                text(&who, "name", &ms.name)?;
                coord(&format!("{who} base_offset"), ms.base_offset)?;
                match ms.top_level {
                    Some(t) => level_ok(t)?,
                    None => size(&format!("{who} height"), ms.height)?,
                }
                let (bottom, top) = self.span(ms.level, ms.base_offset, ms.top_level, ms.height);
                if top <= bottom + TOL {
                    return Err(format!("{who}: its top must be above its base"));
                }
                if let Some(crown) = &ms.top {
                    // Its points first: past that, the rings pair up and the cross sections can be worked out.
                    if crown.len() == ms.boundary.len() {
                        boundary(&format!("{who} top"), crown)?;
                    }
                    if let Some(why) = crate::massing::loft_problem(&ms.boundary, crown) {
                        return Err(format!("{who}: {why}"));
                    }
                }
            }
            Element::Door(o) | Element::Window(o) => {
                let w = self.wall(o.host).ok_or(format!("{who}: host wall {} doesn't exist", self.shown(o.host)))?;
                let t = self.opening_dims(e).map_err(|e| format!("{who}: {e}"))?;
                if let Some(f) = o.family.as_ref().and_then(|n| self.families.get(n)) {
                    self.family_values_ok(&who, o.family.as_deref().unwrap_or_default(), f, &o.params)?;
                    let values = f.values_in(&o.type_name, &o.params, self.thickness(w)).map_err(|e| format!("{who}: {e}"))?;
                    f.pieces(&values).and_then(|_| f.marks(&values)).map_err(|e| format!("{who}: {e}"))?;
                    size(&format!("{who} width"), t.width)?;
                    size(&format!("{who} height"), t.height)?;
                }
                coord(&format!("{who} offset"), o.offset)?;
                coord(&format!("{who} sill"), o.sill)?;
                text(&who, "mark", &o.mark)?;
                // Its opening, its family's datums' middle and bottom (`opening_middle`), in the wall.
                let (middle, sill) = self.opening_middle(o);
                let (a, b) = (middle - t.width / 2.0, middle + t.width / 2.0);
                let length = crate::walls::Axis::of(w).length();
                if a < -TOL || b > length + TOL {
                    return Err(format!(
                        "{who}: {} mm wide at offset {} doesn't fit wall {}, {length} mm long",
                        t.width,
                        o.offset,
                        self.shown(o.host)
                    ));
                }
                // Its sill in the wall: on or over its base, and under its top all across it (which a roof it's attached to may
                // raise). Its head may rise past the top, as Revit lets it: the wall is cut up to its top, a notch open there.
                if sill < 0.0 {
                    return Err(format!("{who}: sill {} is under wall {}'s base; give it a sill of 0 or more", sill, self.shown(o.host)));
                }
                let top =
                    [a, middle, b].map(|s| crate::walls::top_at(self, w, s)).into_iter().fold(f64::INFINITY, f64::min) - self.own_base(w);
                if sill > top - TOL {
                    return Err(format!(
                        "{who}: sill {} is at or over the top of wall {}, {} mm up from its base there, so nothing of it is in the \
                         wall; lower its sill to {} or less, or raise the wall's top",
                        sill,
                        self.shown(o.host),
                        (top * 100.0).round() / 100.0,
                        ((top - TOL) * 100.0).round() / 100.0
                    ));
                }
                let span = OpeningSpan { start: a, end: b, sill, head: sill + t.height, id };
                let list = spans.entry(o.host).or_default();
                let at = list.partition_point(|held| held.start <= a);
                list.insert(at, span);
            }
            Element::Room(r) => {
                level_ok(r.level)?;
                point(&who, r.point)?;
                text(&who, "name", &r.name)?;
                text(&who, "number", &r.number)?;
                kept(&who, r)?;
                known(&who, &r.type_name, &self.types.room)?;
                if r.colour.is_some() {
                    return Err(format!(
                        "{who}: a room's colour on plans is its type's; set it with `type {{category: room, name, colour}}`"
                    ));
                }
                for part in Part::BOTH {
                    let Some(g) = r.finish(part).connected() else { continue };
                    let level = match (part, self.elements.get(g)) {
                        (Part::Floor, Some(Element::Floor(f))) => f.level,
                        (Part::Ceiling, Some(Element::Ceiling(c))) => c.level,
                        _ => return Err(format!("{who}: its {} {} isn't a {} of the project", part.name(), self.shown(g), part.name())),
                    };
                    if !self.same(level, r.level) {
                        return Err(format!("{who}: its {} {} is on another level", part.name(), self.shown(g)));
                    }
                }
                if let Some(t) = r.top_level {
                    level_ok(t)?;
                }
                coord(&format!("{who} base offset"), r.base_offset)?;
                coord(&format!("{who} limit offset"), r.limit_offset)?;
                let (bottom, top) = self.room_span(r);
                if top <= bottom + TOL {
                    return Err(format!(
                        "{who}: the room's top (its upper limit {} + limit offset {}) must be above its bottom (its level {} + \
                         base offset {}); raise the limit offset or lower the base offset",
                        self.elevation(r.top_level.unwrap_or(r.level)),
                        r.limit_offset,
                        self.elevation(r.level),
                        r.base_offset
                    ));
                }
            }
            Element::Dimension3D(d) => {
                if !matches!(self.elements.get(d.view), Some(Element::View3D(_))) {
                    return Err(format!("{who}: view {} isn't a 3D view", self.shown(d.view)));
                }
                for q in std::iter::once(d.at).chain(d.refs.iter().flat_map(|r| std::iter::once(r.at).chain(r.edge.into_iter().flatten())))
                {
                    for v in q {
                        coord(&format!("{who} point"), v)?;
                    }
                }
                if d.refs.iter().any(|r| r.edge.is_some_and(|[a, b]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt() <= TOL)) {
                    return Err(format!("{who}: an edge it measures to has its two ends in one place"));
                }
                if crate::dims3d::length(d) <= TOL {
                    return Err(format!("{who}: it measures nothing: its references are in one place, or one lies on the other's edge"));
                }
                if !self.dimension_types.contains_key(&d.type_name) {
                    let there: Vec<&str> = self.dimension_types.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no dimension type `{}` (there are: {})", d.type_name, there.join(", ")));
                }
                if self.adopt_dimension_types && d.type_name != self.standard_dimension_type_name() {
                    return Err(self.adopted_dimension_error(&who, &d.type_name));
                }
            }
            Element::Dimension(d) => {
                let vertical = d.view.is_some_and(|v| self.section(v).is_some());
                if vertical {
                    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) || d.equal || !d.locked.is_empty() || d.alignment {
                        return Err(format!(
                            "{who}: section/elevation dimensions support aligned and linear measurement, without locks or equality constraints"
                        ));
                    }
                    if d.view != Some(d.level) {
                        return Err(format!("{who}: a section/elevation dimension's anchor must be its view"));
                    }
                } else {
                    level_ok(d.level)?;
                }
                // In a plan view of its level, or a detail (callout) of one of that level's plans.
                if let Some(v) = d.view.filter(|_| !vertical) {
                    let detail = matches!(self.elements.get(v), Some(Element::DetailView(_)))
                        && self.plan_level(v).is_some_and(|l| self.same(l, d.level));
                    if !detail && self.plan_view_of(v, d.level).is_none() {
                        return Err(format!("{who}: view {} isn't a plan view of its level, or a detail of one", self.shown(v)));
                    }
                }
                point(&who, d.at)?;
                if !self.dimension_types.contains_key(&d.type_name) {
                    let there: Vec<&str> = self.dimension_types.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no dimension type `{}` (there are: {})", d.type_name, there.join(", ")));
                }
                if self.adopt_dimension_types && d.type_name != self.standard_dimension_type_name() {
                    return Err(self.adopted_dimension_error(&who, &d.type_name));
                }
                for (what, t) in
                    [("prefix", &d.prefix), ("suffix", &d.suffix), ("above", &d.above), ("below", &d.below), ("replace", &d.replace)]
                {
                    crate::dims::dim_text(&who, what, t)?;
                }
                if d.equal && !(matches!(d.kind, DimKind::Aligned | DimKind::Linear) && d.refs.len() > 2) {
                    return Err(format!("{who}: only an aligned or a linear dimension of two segments or more is kept equal"));
                }
                if !d.locked.is_empty() && !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
                    return Err(format!("{who}: only an aligned or a linear dimension's segments are locked"));
                }
                let mut locks = BTreeSet::new();
                for l in &d.locked {
                    if l.segment >= MAX_POINTS || !locks.insert(l.segment) || !(l.length.is_finite() && l.length.abs() <= MAX_COORD) {
                        return Err(format!("{who}: segment {} is locked twice, at no length, or isn't a segment", l.segment));
                    }
                }
                let mut segments = BTreeSet::new();
                for st in &d.texts {
                    if st.segment >= MAX_POINTS || !segments.insert(st.segment) {
                        return Err(format!("{who}: segment {}'s text is given twice, or there's no such segment", st.segment));
                    }
                    for (what, t) in st.fields() {
                        crate::dims::dim_text(&format!("{who} segment {}", st.segment), what, t)?;
                    }
                }
                match (d.kind, d.refs.len()) {
                    (DimKind::Aligned | DimKind::Linear, 2..=MAX_POINTS)
                    | (DimKind::Angular, 2)
                    | (DimKind::Radial | DimKind::Diameter | DimKind::ArcLength, 1) => {}
                    (DimKind::Aligned | DimKind::Linear, _) => {
                        return Err(format!("{who}: a dimension measures between 2 to {MAX_POINTS} references"));
                    }
                    (DimKind::Angular, _) => return Err(format!("{who}: an angular dimension measures between two lines")),
                    (DimKind::Radial, _) => return Err(format!("{who}: a radial dimension measures one round element")),
                    (DimKind::Diameter, _) => return Err(format!("{who}: a diameter dimension measures one round element")),
                    (DimKind::ArcLength, 3) => {}
                    (DimKind::ArcLength, _) => {
                        return Err(format!(
                            "{who}: an arc length dimension measures along one arc, all of it or between two points on it"
                        ));
                    }
                }
                match (d.kind, d.orient) {
                    (DimKind::Linear, None) => {
                        return Err(format!("{who}: a linear dimension runs horizontal or vertical: give it an `orient`"));
                    }
                    (DimKind::Linear, Some(_)) | (_, None) => {}
                    (_, Some(_)) => return Err(format!("{who}: only a linear dimension has an `orient`; this one is {:?}", d.kind)),
                }
                let linear = d.kind == DimKind::Linear;
                let along = self.measured_along(d);
                // A linked model's element is measured, never held: no locks, no equality, no alignment, and in a plan.
                if let Some(r) = d.refs.iter().find(|r| r.link.is_some()) {
                    if vertical || d.equal || !d.locked.is_empty() || d.alignment {
                        return Err(format!(
                            "{who}: it measures to a linked model's element, which a dimension only measures: in a plan, with no locks or equality"
                        ));
                    }
                    if let Some(l) = r.link
                        && !matches!(self.elements.get(l), Some(Element::Link(_)))
                    {
                        return Err(format!("{who}: {l} isn't a link of this project"));
                    }
                }
                let mut seen = BTreeSet::new();
                let mut first: Option<(Reference, Line)> = None;
                // A link that isn't loaded, or changed so the element is gone, leaves the dimension standing, undrawn.
                let mut lost = false;
                for r in &d.refs {
                    match d.kind {
                        DimKind::Radial => {
                            self.reference_arc(r).map_err(|e| format!("{who}: {e}"))?;
                            continue;
                        }
                        DimKind::Diameter => {
                            self.reference_arc(r).map_err(|e| format!("{who}: {}", e.replace("a radial", "a diameter")))?;
                            continue;
                        }
                        DimKind::ArcLength => {
                            self.arc_span(d).map_err(|e| format!("{who}: {e}"))?;
                            break;
                        }
                        _ => {}
                    }
                    let what = format!("{} {}", self.cat(r.id), self.shown(r.id));
                    if r.point.is_some() && d.kind == DimKind::Angular {
                        return Err(format!("{who}: it measures to an end of {what}; an angle is between two lines"));
                    }
                    let line = match crate::drawing_plane::reference(self, d.view, r) {
                        Ok(line) => line,
                        Err(_) if r.link.is_some() => {
                            lost = true;
                            continue;
                        }
                        Err(e) => return Err(format!("{who}: {e}")),
                    };
                    if !seen.insert((r.id, r.face, r.point, r.link)) {
                        let at = match r.point {
                            Some(End::Start) => "start of its ",
                            Some(End::End) => "end of its ",
                            None => "",
                        };
                        return Err(format!("{who}: it measures to {what}'s {at}{} twice", r.face.name()));
                    }
                    if r.point.is_some() {
                        continue;
                    }
                    if let (true, Some(n)) = (linear, along)
                        && !geom::parallel(line.0, line.1, P2(0.0, 0.0), n.perp())
                    {
                        let way = if d.orient == Some(Orient::Horizontal) { "horizontal" } else { "vertical" };
                        return Err(format!(
                            "{who}: {what} isn't square to a {way} dimension; measure to its ends, or make the dimension aligned"
                        ));
                    }
                    match first {
                        None => first = Some((*r, line)),
                        Some((f, (a, b))) => {
                            let parallel = geom::parallel(a, b, line.0, line.1);
                            let other = format!("{} {}", self.cat(f.id), self.shown(f.id));
                            if d.kind == DimKind::Aligned && !parallel {
                                return Err(format!(
                                    "{who}: {what} isn't parallel to {other}; a dimension measures between parallel walls and grids"
                                ));
                            }
                            if d.kind == DimKind::Angular && parallel {
                                return Err(format!("{who}: {what} is parallel to {other}; an angle is between lines that meet"));
                            }
                        }
                    }
                }
                if matches!(d.kind, DimKind::Aligned | DimKind::Linear) && along.is_none() && !lost {
                    return Err(format!("{who}: its points are all in one place, so it has no way to run"));
                }
            }
            Element::Text(Note { view, .. })
            | Element::Annotation(Annotation { view, .. })
            | Element::Table(crate::table::Table { view, .. })
            | Element::DetailLine(DetailLine { view, .. })
            | Element::FilledRegion(FilledRegion { view, .. }) => {
                view_ok(*view, true)?;
                self.annotation_ok(&who, e)?;
            }
            Element::DetailGroup(g) => {
                view_ok(g.view, true)?;
                point(&who, g.at)?;
                coord(&format!("{who} angle"), g.angle)?;
                crate::groups::check_instance(self, id, &who, e, grouped)?;
                placing(&who, members_placed, g.view, g.members.len())?;
            }
            Element::ModelGroup(g) => {
                level_ok(g.level)?;
                point(&who, g.at)?;
                coord(&format!("{who} angle"), g.angle)?;
                for l in &g.levels {
                    level_ok(*l)?;
                }
                crate::groups::check_instance(self, id, &who, e, grouped)?;
            }
            Element::RepeatingDetail(r) => {
                view_ok(r.view, true)?;
                point(&who, r.start)?;
                point(&who, r.end)?;
                if !(r.spacing.is_finite() && r.spacing >= 1.0 && r.spacing <= MAX_COORD) {
                    return Err(format!("{who}: spacing {} mm isn't from 1 mm to {MAX_COORD}", r.spacing));
                }
                if r.places().is_none() {
                    return Err(format!(
                        "{who}: it would repeat more than {} times; space it wider or draw it shorter",
                        crate::groups::MAX_REPEATS
                    ));
                }
                let Some(t) = self.detail_groups.get(&r.type_name) else {
                    let there: Vec<&str> = self.detail_groups.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no detail group `{}` (there are: {})", r.type_name, there.join(", ")));
                };
                placing(&who, members_placed, r.view, t.members.len().saturating_mul(r.count()))?;
            }
            Element::PointCloud(pc) => {
                if !self.clouds.contains_key(&pc.cloud) {
                    return Err(format!("{who}: the project holds no scan named `{}`", pc.cloud));
                }
                level_ok(pc.level)?;
                point(&format!("{who} at"), pc.at)?;
                coord(&format!("{who} offset"), pc.offset)?;
                coord(&format!("{who} angle"), pc.angle)?;
            }
            Element::ProjectInfo(info) => {
                info.check(&who)?;
                if let Some(k) =
                    info.params.keys().find(|k| phasing::reserved(k) || crate::paint::reserved(k) || crate::massing::reserved(k))
                {
                    return Err(format!("{who}: the project has no `{k}`: phases, design options, paint and masses are its elements'"));
                }
                if let Some(first) = project_info.replace(id) {
                    return Err(format!("{who}: the project's information is element {first}; a project has one, set with `project_info`"));
                }
            }
            Element::Image(im) => {
                if !self.images.contains_key(&im.picture) {
                    return Err(format!("{who}: the project holds no picture `{}`", im.picture));
                }
                level_ok(im.level)?;
                point(&format!("{who} at"), im.at)?;
                if !(im.width.is_finite() && im.width > 0.0 && im.width <= MAX_IMAGE_WIDTH) {
                    return Err(format!("{who}: its width is above 0 and up to {MAX_IMAGE_WIDTH} mm, not {}", im.width));
                }
                if im.path.as_ref().is_some_and(|p| p.len() > MAX_TEXT) {
                    return Err(format!("{who}: its path is longer than {MAX_TEXT} bytes"));
                }
                if let Some(v) = im.view
                    && !(matches!(self.elements.get(v), Some(Element::Level(_) | Element::PlanView(_)))
                        && self.plan_level(v).map(|l| self.guid(l)) == Some(im.level))
                {
                    return Err(format!(
                        "{who}: view {} isn't a plan of its level; an image shows in one of its level's plans",
                        self.shown(v)
                    ));
                }
            }
            Element::CadImport(ci) => {
                if !self.cads.contains_key(&ci.cad) {
                    return Err(format!("{who}: the project holds no CAD drawing named `{}`", ci.cad));
                }
                level_ok(ci.level)?;
                point(&format!("{who} at"), ci.at)?;
                coord(&format!("{who} angle"), ci.angle)?;
                if !(ci.origin.is_finite()
                    && ci.origin.0.abs() <= crate::dxf::MAX_FILE_COORD
                    && ci.origin.1.abs() <= crate::dxf::MAX_FILE_COORD)
                {
                    return Err(format!("{who}: origin {:?} is past what a drawing holds", ci.origin));
                }
                if !CAD_SCALE.contains(&ci.scale) {
                    return Err(format!(
                        "{who}: a scale of {} mm to the drawing's unit isn't one; give one from {} to {}",
                        ci.scale,
                        CAD_SCALE.start(),
                        CAD_SCALE.end()
                    ));
                }
                if let Some(v) = ci.view
                    && !(matches!(self.elements.get(v), Some(Element::Level(_) | Element::PlanView(_)))
                        && self.plan_level(v).map(|l| self.guid(l)) == Some(ci.level))
                {
                    return Err(format!(
                        "{who}: view {} isn't a plan of its level; an import shows in one of its level's plans",
                        self.shown(v)
                    ));
                }
                if ci.hidden.len() > MAX_HIDDEN {
                    return Err(format!("{who}: it hides {} layers; up to {MAX_HIDDEN}", ci.hidden.len()));
                }
                for layer in &ci.hidden {
                    text(&format!("{who} hidden layer"), "name", layer)?;
                }
                if let Some(b) = self.cad_box(id) {
                    for p in b {
                        point(&format!("{who}: the drawing, placed,"), p)
                            .map_err(|e| format!("{e}; place it nearer the origin (`position`: center), or at another `scale`"))?;
                    }
                }
            }
            Element::NorthArrow(n) => {
                if self.plan_level(n.view).is_none() {
                    return Err(format!("{who}: place a north arrow in a plan"));
                }
                point(&who, n.at)?;
            }
            Element::Spot(sp) => {
                view_ok(sp.view, false)?;
                point(&who, sp.at)?;
                if let Some(e) = sp.end {
                    point(&who, e)?;
                }
                if let Some(t) = &sp.type_name {
                    let (what, there) = if sp.coordinate {
                        ("spot coordinate", self.spot_coordinate_types.keys().map(String::as_str).collect::<Vec<_>>())
                    } else {
                        ("spot elevation", self.spot_elevation_types.keys().map(String::as_str).collect::<Vec<_>>())
                    };
                    let contains =
                        if sp.coordinate { self.spot_coordinate_types.contains_key(t) } else { self.spot_elevation_types.contains_key(t) };
                    if !contains {
                        return Err(format!("{who}: there's no {what} type `{t}` (there are: {})", there.join(", ")));
                    }
                }
                if self.adopt_dimension_types
                    && !sp.coordinate
                    && let Some(wanted) = self.adopted_spot_type_name()
                {
                    let actual = sp.type_name.as_deref().unwrap_or("none");
                    let holds = match &sp.type_name {
                        Some(t) => t == &wanted,
                        None => crate::elevation_types::default_spot_type(&self.spot_elevation_types) == Some(&wanted),
                    };
                    if !holds {
                        return Err(self.adopted_annotation_error(&who, "spot elevation type", actual, &wanted));
                    }
                }
                match (self.plan_level(sp.view), sp.host) {
                    (None, _) if sp.coordinate => return Err(format!("{who}: a spot coordinate reads north and east: place it in a plan")),
                    (Some(_), None) if !sp.coordinate => {
                        return Err(format!("{who}: a spot elevation in a plan reads an element's top; give `host`"));
                    }
                    (_, Some(h)) if !self.elements.contains_key(h) => return Err(format!("{who}: element {h} doesn't exist")),
                    _ => {}
                }
            }
            Element::Schedule(sc) => {
                text(&who, "name", &sc.name)?;
                if sc.name.trim().is_empty() {
                    return Err(format!("{who}: a view needs a name"));
                }
                crate::schedule::check(self, sc).map_err(|e| format!("{who} (`{}`): {e}", sc.name))?;
                if let Some((of, name)) = crate::schedule::builtin(Some(&sc.name), None)
                    && !twins.insert(of)
                {
                    return Err(format!("{who} (`{}`): another schedule is already the {of}s' {name}; call it something else", sc.name));
                }
                if !view_names.insert(sc.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", sc.name));
                }
            }
            Element::DetailView(v) => {
                text(&who, "name", &v.name)?;
                if v.name.trim().is_empty() {
                    return Err(format!("{who}: a view needs a name"));
                }
                if !matches!(
                    self.elements.get(v.parent),
                    Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_))
                ) {
                    return Err(format!(
                        "{who}: parent {} isn't a plan, a section or an elevation; a detail is a fragment of one",
                        self.shown(v.parent)
                    ));
                }
                if self.same(v.parent, id) {
                    return Err(format!("{who}: it can't be a detail of itself"));
                }
                let [a, b] = v.region;
                coord(&format!("{who} region"), a.0)?;
                coord(&format!("{who} region"), a.1)?;
                coord(&format!("{who} region"), b.0)?;
                coord(&format!("{who} region"), b.1)?;
                if !(a.0 < b.0 - TOL && a.1 < b.1 - TOL) {
                    return Err(format!("{who}: its region runs from a south-west or bottom-left corner to a north-east or top-right one"));
                }
                if !(v.scale.is_finite() && (1.0..=50.0).contains(&v.scale)) {
                    return Err(format!("{who}: its scale is 1 : 1 to 1 : 50, not 1 : {}", v.scale));
                }
                if let Some(mark) = v.mark {
                    point(&format!("{who} mark"), mark)?;
                }
                v.graphics.check(self).map_err(|e| format!("{who}: {e}"))?;
                if !view_names.insert(v.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", v.name));
                }
            }
            Element::PlanView(v) => {
                text(&who, "name", &v.name)?;
                if v.name.trim().is_empty() {
                    return Err(format!("{who}: a view needs a name"));
                }
                level_ok(v.level)?;
                range_ok(&who, &v.view_range)?;
                self.check_range(&who, id)?;
                if let Some([a, b]) = v.crop {
                    crop(&who, a, b)?;
                }
                v.graphics.check(self).map_err(|e| format!("{who}: {e}"))?;
                // A level's name is its own plan's; a view of it takes another.
                if self.levels().iter().any(|(_, l)| l.name == v.name) {
                    return Err(format!("{who}: a level is already named `{}`; a plan view of it needs another name", v.name));
                }
                if let Some(p) = v.parent {
                    // Of a level's own plan, or of a plan view that is no dependent itself, on the same level.
                    let primary = match self.elements.get(p) {
                        Some(Element::Level(_)) => p == v.level,
                        Some(Element::PlanView(o)) => o.parent.is_none() && o.level == v.level,
                        _ => false,
                    };
                    if !primary {
                        return Err(format!(
                            "{who}: a dependent view hangs from a plan of its own level that is no dependent itself, not {}",
                            self.shown(p)
                        ));
                    }
                }
                if !view_names.insert(v.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", v.name));
                }
            }
            Element::Link(l) => {
                text(&who, "name", &l.name)?;
                if l.name.trim().is_empty() || l.path.trim().is_empty() || l.path.chars().count() > MAX_TEXT {
                    return Err(format!("{who}: a link needs a name and the path of a file, up to {MAX_TEXT} characters"));
                }
                point(&format!("{who} at"), l.at)?;
                if !(l.angle.is_finite() && l.angle.abs() <= 360.0) {
                    return Err(format!("{who}: its angle {}° isn't between -360° and 360°", l.angle));
                }
                if !link_names.insert(l.name.as_str()) {
                    return Err(format!("{who}: another link is already named `{}`", l.name));
                }
            }
            Element::View3D(v) => {
                text(&who, "name", &v.name)?;
                if v.name.trim().is_empty() {
                    return Err(format!("{who}: a view needs a name"));
                }
                coord(&format!("{who} azimuth"), v.azimuth)?;
                if !(-89.0..=89.0).contains(&v.elevation) {
                    return Err(format!("{who}: elevation {}° isn't between -89° and 89°", v.elevation));
                }
                v.graphics.check(self).map_err(|e| format!("{who}: {e}"))?;
                if let Some(b) = &v.section_box {
                    section_box_ok(&who, b)?;
                }
                if let Some(p) = &v.perspective
                    && !(crate::view3d::MIN_LENS..=crate::view3d::MAX_LENS).contains(&p.lens)
                {
                    let (lo, hi) = (crate::view3d::MIN_LENS, crate::view3d::MAX_LENS);
                    return Err(format!("{who}: a {} mm lens is no camera's; a perspective's lens is {lo} to {hi} mm", p.lens));
                }
                if let Some(cam) = &v.camera {
                    camera_ok(&who, cam)?;
                }
                if let Some(frame) = &v.parallel_frame {
                    if !(0.001..=MAX_COORD).contains(&frame.height) {
                        return Err(format!("{who}: the parallel view's height is out of range"));
                    }
                    for position in frame.target {
                        if !position.is_finite() || position.abs() > MAX_COORD {
                            return Err(format!("{who}: the parallel view's centre is out of range"));
                        }
                    }
                }
                v.background.check(&self.images).map_err(|e| format!("{who}: {e}"))?;
                if v.display.silhouette > crate::view3d::MAX_SILHOUETTE {
                    let most = crate::view3d::MAX_SILHOUETTE;
                    return Err(format!("{who}: a silhouette {} px wide is wider than the {most} px one may be", v.display.silhouette));
                }
                if let Some(wp) = &v.work_plane {
                    if !wp.offset.is_finite() || wp.offset.abs() > MAX_COORD {
                        return Err(format!("{who}: its work plane's offset {} isn't a length", wp.offset));
                    }
                    wp.resolve(self).map_err(|e| format!("{who}: {e}"))?;
                }
                if !view_names.insert(v.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", v.name));
                }
            }
            Element::Section(v) | Element::Elevation(v) => {
                text(&who, "name", &v.name)?;
                if v.name.trim().is_empty() {
                    return Err(format!("{who}: a view needs a name"));
                }
                line(&who, v.start, v.end)?;
                if let Some(n) = v.near {
                    coord(&format!("{who} near"), n)?;
                    if n < 0.0 {
                        return Err(format!("{who}: its near clip {n} mm is before its line; it starts at 0 or more, the way it looks"));
                    }
                    if let Some(d) = v.depth
                        && n >= d - TOL
                    {
                        return Err(format!(
                            "{who}: its near clip {n} mm isn't before its far clip {d} mm; the band it sees needs room between them"
                        ));
                    }
                }
                if let Some(d) = v.depth {
                    size(&format!("{who} depth"), d)?;
                }
                for (what, q) in v.mark.iter().map(|q| ("mark", q)).chain(v.reference.iter().flatten().map(|q| ("reference", q))) {
                    coord(&format!("{who} {what}"), q.0)?;
                    coord(&format!("{who} {what}"), q.1)?;
                }
                if let Some([bottom, top]) = v.crop {
                    coord(&format!("{who} crop"), bottom)?;
                    coord(&format!("{who} crop"), top)?;
                    if bottom >= top - TOL {
                        return Err(format!("{who}: its crop runs from a bottom up to a top above it, not from {bottom} to {top}"));
                    }
                }
                v.graphics.check(self).map_err(|e| format!("{who}: {e}"))?;
                if let Some(t) = &v.type_name {
                    let (what, there) = match e {
                        Element::Section(_) => ("section", self.section_types.keys().map(String::as_str).collect::<Vec<_>>()),
                        _ => ("elevation", self.elevation_types.keys().map(String::as_str).collect::<Vec<_>>()),
                    };
                    let contains = if matches!(e, Element::Section(_)) {
                        self.section_types.contains_key(t)
                    } else {
                        self.elevation_types.contains_key(t)
                    };
                    if !contains {
                        return Err(format!("{who}: there's no {what} type `{t}` (there are: {})", there.join(", ")));
                    }
                }
                if self.adopt_dimension_types {
                    let (wanted, what) = if matches!(e, Element::Section(_)) {
                        (self.adopted_section_type_name(), "section type")
                    } else {
                        (self.adopted_elevation_type_name(), "elevation type")
                    };
                    if let Some(wanted) = wanted {
                        let actual = v.type_name.as_deref().unwrap_or("none");
                        let holds = match &v.type_name {
                            Some(t) => t == &wanted,
                            None => {
                                if matches!(e, Element::Section(_)) {
                                    crate::headings::default_section_type(&self.section_types) == Some(&wanted)
                                } else {
                                    crate::headings::default_elevation_type(&self.elevation_types) == Some(&wanted)
                                }
                            }
                        };
                        if !holds {
                            return Err(self.adopted_annotation_error(&who, what, actual, &wanted));
                        }
                    }
                }
                if !view_names.insert(v.name.as_str()) {
                    return Err(format!("{who}: another view is already named `{}`", v.name));
                }
            }
            Element::Component(c) => {
                let f = self.families.get(&c.family).ok_or_else(|| {
                    let names: Vec<&str> = self.families.keys().map(String::as_str).collect();
                    format!("{who}: family `{}` doesn't exist (there are: {})", c.family, names.join(", "))
                })?;
                crate::electrical::check_panel(self, id, c)?;
                if f.category.hosted() {
                    return Err(format!(
                        "{who}: family `{}` is a door's or a window's: it stands in a wall, placed with `door` or `window`",
                        c.family
                    ));
                }
                level_ok(c.level)?;
                point(&who, c.at)?;
                coord(&format!("{who} angle"), c.angle)?;
                coord(&format!("{who} offset"), c.offset)?;
                // Its tilt, where it has one: two unit directions square to each other, on no plane and placed by no points,
                // which tilt a component themselves.
                if let Some([x, z]) = c.tilt {
                    let unit = |v: [f64; 3]| {
                        v.iter().all(|k| k.is_finite()) && ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() - 1.0).abs() < 1e-6
                    };
                    if !(unit(x) && unit(z) && (x[0] * z[0] + x[1] * z[1] + x[2] * z[2]).abs() < 1e-6) {
                        return Err(format!("{who}: its tilt's x and z must be unit directions square to each other, not {x:?} and {z:?}"));
                    }
                    if c.host.is_some() || self.placed_by_points(c) {
                        return Err(format!(
                            "{who}: it is tilted, and stands on a work plane or is placed by its points, which tilt it themselves"
                        ));
                    }
                }
                // On a reference plane, only a work plane-based family's component, and never an adaptive one: it is placed
                // by its own points.
                if let Some(h) = &c.host {
                    if self.placed_by_points(c) {
                        return Err(format!(
                            "{who}: it is hosted on {}, and adaptive components take their place from their points (family \
                             `{}` is adaptive): move its points (`adaptive_move`, `adaptive_place`) instead, or put it on a level \
                             (`edit_work_plane` with `host` `level`)",
                            self.work_plane_name(c),
                            c.family
                        ));
                    }
                    match (h.host, self.elements.get(h.host.guid())) {
                        (HostRef::Plane(_), Some(Element::RefPlane(_))) => {}
                        (HostRef::Plane(_), Some(other)) => {
                            return Err(format!(
                                "{who}: its host, {} {}, isn't a reference plane",
                                other.category(),
                                self.shown(h.host.guid())
                            ));
                        }
                        (HostRef::Plane(_), None) => {
                            return Err(format!("{who}: its host, reference plane {}, doesn't exist", self.shown(h.host.guid())));
                        }
                        (HostRef::Face { face, .. }, Some(e)) if face.of(e.category()) => {}
                        (HostRef::Face { face, .. }, Some(e)) if matches!(e.category(), "wall" | "floor" | "ceiling" | "roof") => {
                            let has = if e.category() == "wall" { "exterior and interior" } else { "top and bottom" };
                            return Err(format!(
                                "{who}: its host, {} {}, has no face `{}` to host on; its faces are {has}",
                                e.category(),
                                self.shown(h.host.guid()),
                                face.name()
                            ));
                        }
                        (HostRef::Face { .. }, Some(e)) => {
                            return Err(format!(
                                "{who}: its host, {} {}, has no faces to host on: a component goes on a face of a wall, a floor, \
                                 a ceiling or a roof",
                                e.category(),
                                self.shown(h.host.guid())
                            ));
                        }
                        (HostRef::Face { .. }, None) => {
                            return Err(format!("{who}: its host, element {}, doesn't exist", self.shown(h.host.guid())));
                        }
                    }
                    if !f.work_plane_based {
                        return Err(format!(
                            "{who}: it is hosted on {}, and family `{}` isn't work plane-based: turn its `work_plane_based` \
                             option on, or put the component on a level (`edit_work_plane` with `host` `level`)",
                            self.work_plane_name(c),
                            c.family
                        ));
                    }
                    coord(&format!("{who} host uv"), h.uv[0])?;
                    coord(&format!("{who} host uv"), h.uv[1])?;
                    coord(&format!("{who} offset from host"), h.offset)?;
                }
                self.family_values_ok(&who, &c.family, f, &c.params)?;
                if let Some(placement) = &c.adaptive {
                    if f.adaptive.is_none() {
                        return Err(format!("{who}: adaptive placement requires an adaptive family"));
                    }
                    placement.check().map_err(|e| format!("{who}: {e}"))?;
                }
                // Its shape, built once for each family, type and values the project's components have.
                let build = || f.values(&c.type_name, &c.params).and_then(|v| f.pieces(&v).and(f.marks(&v))).map(|_| ());
                let built = shapes.entry(self.shape_key(c)).or_insert_with(build).clone();
                built.map_err(|e| format!("{who}: {e}"))?;
            }
            Element::Column(col) | Element::StructuralColumn(col) | Element::Footing(col) => {
                let types = match e {
                    Element::StructuralColumn(_) => &self.types.structural_column,
                    Element::Footing(_) => &self.types.footing,
                    _ => &self.types.column,
                };
                known(&who, &col.type_name, types)?;
                level_ok(col.level)?;
                point(&who, col.at)?;
                coord(&format!("{who} angle"), col.angle)?;
                coord(&format!("{who} base_offset"), col.base_offset)?;
                match col.top_level {
                    Some(t) => level_ok(t)?,
                    None => size(&format!("{who} height"), col.height)?,
                }
                coord(&format!("{who} top offset"), col.top_offset)?;
                for (what, at) in [("attach_top", col.attach_top), ("attach_base", col.attach_base)] {
                    if let Some(a) = at {
                        if matches!(e, Element::Footing(_)) {
                            return Err(format!("{who}: a footing has no {what}"));
                        }
                        if !matches!(self.elements.get(a), Some(Element::Roof(_) | Element::Floor(_))) {
                            return Err(format!("{who}: {what} {} isn't a roof or a floor", self.shown(a)));
                        }
                    }
                }
                let (bottom, top) = self.column_span(e);
                if top <= bottom + TOL {
                    return Err(format!(
                        "{who}: its top ({top:.0} mm) must be above its base ({bottom:.0} mm); raise its top constraint, or attach it to something over its base"
                    ));
                }
            }
            run_arm!(r) => {
                let (category, none) = (e.category(), BTreeMap::new());
                let t = known(&who, &r.type_name, self.types.runs.get(category).unwrap_or(&none))?;
                level_ok(r.level)?;
                point(&format!("{who} start"), r.start)?;
                point(&format!("{who} end"), r.end)?;
                coord(&format!("{who} offset"), r.offset)?;
                if let Some(o) = r.end_offset {
                    coord(&format!("{who} end_offset"), o)?;
                }
                text(&who, "system", &r.system)?;
                crate::runs::check(&who, category, &crate::runs::Geom::of(self, r, t))?;
            }
            Element::Stair(st) => {
                if !st.type_name.is_empty() {
                    known(&who, &st.type_name, &self.types.stair)?;
                }
                level_ok(st.level)?;
                point(&who, st.start)?;
                coord(&format!("{who} angle"), st.angle)?;
                coord(&format!("{who} offset"), st.offset)?;
                if let Some(sp) = st.spiral {
                    coord(&format!("{who} spiral radius"), sp.radius)?;
                    if sp.radius.abs() < st.width / 2.0 - TOL || sp.radius.abs() > 1e6 {
                        return Err(format!(
                            "{who}: a spiral's `radius` is to the stair's middle line, half its width ({}) or more, not {}",
                            st.width / 2.0,
                            sp.radius
                        ));
                    }
                    if !(sp.sweep == 0.0 || (5.0..=3600.0).contains(&sp.sweep)) {
                        return Err(format!(
                            "{who}: a spiral turns through 5 to 3600 degrees (`sweep`), or 0 for treads of its `tread` on the middle line, not {}",
                            sp.sweep
                        ));
                    }
                    if !st.landings.is_empty() {
                        return Err(format!("{who}: a spiral stair has no landings"));
                    }
                    if st.multistorey {
                        return Err(format!("{who}: a spiral stair is not multistorey yet; give each storey its own"));
                    }
                }
                if st.edges.len() > 256 {
                    return Err(format!("{who}: a stair has 256 landing edges moved at most, not {}", st.edges.len()));
                }
                for e in &st.edges {
                    coord(&format!("{who} landing edge"), e.by)?;
                    if !(-360.0..=360.0).contains(&e.normal) || e.landing > 10_000 {
                        return Err(format!(
                            "{who}: a landing edge faces -360 to 360 degrees from the way the stair starts, of a landing 0 to 10000, not {} of {}",
                            e.normal, e.landing
                        ));
                    }
                }
                if !st.path.is_empty() {
                    if st.path.len() > 200 {
                        return Err(format!("{who}: a stair's path has 200 segments at most, not {}", st.path.len()));
                    }
                    if !st.landings.is_empty() || st.spiral.is_some() || !st.sketch.is_empty() {
                        return Err(format!(
                            "{who}: a stair drawn along a `path` has no `landings`, `spiral` or `sketch`: its landings are segments of the path"
                        ));
                    }
                    if st.path.iter().all(|s| s.landing) {
                        return Err(format!("{who}: a stair's path has a flight of steps in it, not landings alone"));
                    }
                    let mut from = st.start;
                    for (i, seg) in st.path.iter().enumerate() {
                        point(&who, seg.to)?;
                        coord(&format!("{who} path arc"), seg.arc)?;
                        if seg.to.dist(from) < 1.0 {
                            return Err(format!("{who}: segment {} of its path goes nowhere; each goes on to another point", i + 1));
                        }
                        if seg.arc.abs() > 340.0 || (seg.arc != 0.0 && seg.arc.abs() < 1.0) {
                            return Err(format!(
                                "{who}: an arc of its path turns through 1 to 340 degrees, or 0 for a straight segment, not {}",
                                seg.arc
                            ));
                        }
                        if seg.winders > 30 || (seg.winders > 0 && seg.landing) {
                            return Err(format!(
                                "{who}: `winders` (30 at most) go round the corner where a flight meets the flight before it, not on a landing"
                            ));
                        }
                        from = seg.to;
                    }
                }
                if !st.sketch.is_empty() {
                    if !(2..=1000).contains(&st.sketch.len()) {
                        return Err(format!("{who}: a stair drawn by hand has 2 to 1000 risers, not {}", st.sketch.len()));
                    }
                    if !st.landings.is_empty() || st.spiral.is_some() {
                        return Err(format!(
                            "{who}: a stair drawn by hand has no `landings` and no `spiral`: a landing is a deep tread of it"
                        ));
                    }
                    for (i, step) in st.sketch.iter().enumerate() {
                        point(&who, step.riser[0])?;
                        point(&who, step.riser[1])?;
                        if step.riser[0].dist(step.riser[1]) < 1.0 {
                            return Err(format!("{who}: riser {} is a point; a riser is a line from its left end to its right", i + 1));
                        }
                        if step.outline.len() > 64 || (1..3).contains(&step.outline.len()) {
                            return Err(format!("{who}: the outline of tread {} has 3 to 64 corners, or none", i + 1));
                        }
                        for q in &step.outline {
                            point(&who, *q)?;
                        }
                    }
                }
                if st.multistorey && st.top_level.is_none() {
                    return Err(format!("{who}: a multistorey stair climbs to a `top_level`, and stands on each level on the way"));
                }
                match st.top_level {
                    Some(t) => level_ok(t)?,
                    None => size(&format!("{who} height"), st.height)?,
                }
                for (what, v) in [("width", st.width), ("riser", st.riser), ("tread", st.tread)] {
                    size(&format!("{who} {what}"), v)?;
                }
                for w in st.path.iter().filter_map(|s| s.width) {
                    size(&format!("{who} path width"), w)?;
                }
                for (what, v) in [("base_offset", st.base_offset), ("top_offset", st.top_offset)] {
                    coord(&format!("{who} {what}"), v)?;
                }
                let (bottom, top) = self.stair_span(st);
                if top <= bottom + TOL {
                    return Err(format!("{who}: its top ({top} mm) is under its foot ({bottom} mm); check its offsets"));
                }
                // Every storey: a multistorey stair's upper ones have the risers their own heights ask, and plan and 3D lay
                // them all out.
                for (i, (_, _, rise)) in self.storeys(st).into_iter().enumerate() {
                    let (n, _, _) = self.flight_of(st, rise);
                    if !(2..=MAX_RISERS).contains(&n) {
                        let storey = if i == 0 { String::new() } else { format!(" in its storey {}", i + 1) };
                        return Err(format!(
                            "{who}: {n} risers{storey}; a stair takes 2 to {MAX_RISERS}, so check its height and its riser ({} mm)",
                            st.riser
                        ));
                    }
                }
                let (n, _, _) = self.flight(st);
                landings(&who, &st.landings, Some(f64::from(n)))?;
            }
            Element::Ramp(r) => {
                if !r.type_name.is_empty() {
                    known(&who, &r.type_name, &self.types.ramp)?;
                }
                level_ok(r.level)?;
                point(&who, r.start)?;
                coord(&format!("{who} angle"), r.angle)?;
                match r.top_level {
                    Some(t) => level_ok(t)?,
                    None => size(&format!("{who} height"), r.height)?,
                }
                size(&format!("{who} width"), r.width)?;
                if !(1.0..=50.0).contains(&r.slope) {
                    return Err(format!("{who}: slope {}% isn't from 1% to 50%", r.slope));
                }
                crate::sketch::check(&who, &r.sketch)?;
                crate::ramps::check(&who, self, r)?;
                let (bottom, top) = self.span(r.level, 0.0, r.top_level, r.height);
                if top <= bottom + TOL && r.path.is_empty() {
                    return Err(format!("{who}: its top must be above its base"));
                }
                coord(&format!("{who} length"), (top - bottom) / r.slope * 100.0)?;
                landings(&who, &r.landings, None)?;
                if let Some(l) = r.landings.last().filter(|l| l.at >= top - bottom - TOL) {
                    return Err(format!("{who}: a landing {} mm up isn't below its top, {} mm up", l.at, top - bottom));
                }
            }
            Element::Railing(rl) => {
                let t = known(&who, &rl.type_name, &self.types.railing)?;
                level_ok(rl.level)?;
                coord(&format!("{who} base_offset"), rl.base_offset)?;
                match (rl.host, rl.side) {
                    (Some(h), Some(_)) => {
                        if !matches!(self.elements.get(h), Some(Element::Stair(_) | Element::Ramp(_))) {
                            return Err(format!("{who}: host {} isn't a stair or a ramp", self.shown(h)));
                        }
                    }
                    (Some(_), None) => {
                        return Err(format!("{who}: a railing on a stair or a ramp runs along its left or its right side"));
                    }
                    (None, _) => {}
                }
                if rl.host.is_none() || !rl.path.is_empty() {
                    if rl.path.len() < 2 || rl.path.len() > MAX_POINTS {
                        return Err(format!("{who}: a path needs 2 to {MAX_POINTS} points"));
                    }
                    for p in &rl.path {
                        point(&who, *p)?;
                    }
                }
                if rl.hosts.len() > MAX_POINTS {
                    return Err(format!("{who}: {} hosts; a railing follows up to {MAX_POINTS}", rl.hosts.len()));
                }
                for (i, h) in rl.hosts.iter().enumerate() {
                    if rl.host == Some(*h) || rl.hosts.get(..i).is_some_and(|before| before.contains(h)) {
                        return Err(format!("{who}: host {} is listed twice", self.shown(*h)));
                    }
                    if !matches!(
                        self.elements.get(*h),
                        Some(Element::Stair(_) | Element::Ramp(_) | Element::Floor(_) | Element::Roof(_) | Element::Toposolid(_))
                    ) {
                        return Err(format!("{who}: host {} isn't a stair, a ramp, a floor, a roof or a toposolid", self.shown(*h)));
                    }
                }
                let line = crate::stairs::railing(self, rl);
                let length: f64 = line.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0.0, |(a, b)| a.0.dist(b.0))).sum();
                if length <= TOL {
                    return Err(format!("{who}: its path has no length"));
                }
                crate::railings::check_count(&who, t, length)?;
                crate::railings::check_edits(self, &who, rl)?;
            }
            Element::Roof(r) => {
                known(&who, &r.type_name, &self.types.roof)?;
                level_ok(r.level)?;
                coord(&format!("{who} overhang"), r.overhang)?;
                coord(&format!("{who} offset"), r.offset)?;
                match &r.extrusion {
                    Some(x) => {
                        line(&who, x.line[0], x.line[1])?;
                        if !(2..=MAX_POINTS).contains(&x.profile.len()) {
                            return Err(format!("{who}: an extrusion's profile needs 2 to {MAX_POINTS} points"));
                        }
                        for p in &x.profile {
                            point(&who, *p)?;
                        }
                        if x.profile.windows(2).any(|w| w.first().zip(w.get(1)).is_none_or(|(a, b)| b.0 - a.0 <= TOL)) {
                            return Err(format!("{who}: its profile runs along its line one way, each point past the one before"));
                        }
                        coord(&format!("{who} from"), x.from)?;
                        coord(&format!("{who} to"), x.to)?;
                        if x.to - x.from <= TOL {
                            return Err(format!("{who}: it's swept across its line from `from` to `to`, further to the left"));
                        }
                    }
                    None => {
                        boundary(&who, &r.boundary)?;
                        if !(0.0..=MAX_SLOPE).contains(&r.slope) {
                            return Err(format!("{who}: slope {}° isn't from 0° (flat) to {MAX_SLOPE}°", r.slope));
                        }
                    }
                }
                if r.openings.len() > MAX_ROOF_POINTS {
                    return Err(format!("{who}: {} openings, more than {MAX_ROOF_POINTS}", r.openings.len()));
                }
                for o in &r.openings {
                    boundary(&format!("{who} opening"), o)?;
                }
                if r.extrusion.is_some() && !r.courtyards.is_empty() {
                    return Err(format!("{who}: courtyards are holes in a roof's footprint; cut an extrusion roof with `openings`"));
                }
                if r.courtyards.iter().map(Vec::len).sum::<usize>() > MAX_ROOF_POINTS {
                    return Err(format!("{who}: its courtyards have more than {MAX_ROOF_POINTS} points between them"));
                }
                for (i, c) in r.courtyards.iter().enumerate() {
                    boundary(&format!("{who} courtyard {i}"), c)?;
                }
                holes(&who, "courtyard", &r.boundary, &r.courtyards)?;
                if !r.slopes.is_empty() {
                    let n = r.edges().count();
                    if r.extrusion.is_some() {
                        return Err(format!("{who}: an extrusion roof has no footprint edges to give `slopes`; leave it empty"));
                    }
                    if r.slopes.len() != n {
                        return Err(format!(
                            "{who}: `slopes` has {} numbers for its {n} edges (one for each, the courtyards' after the boundary's; 0 for the roof's slope), or leave it empty",
                            r.slopes.len()
                        ));
                    }
                    if let Some((i, s)) = r.slopes.iter().enumerate().find(|(_, s)| !(0.0..=MAX_SLOPE).contains(*s)) {
                        return Err(format!("{who}: edge {i}'s slope {s}° isn't from 0° (the roof's slope) to {MAX_SLOPE}°"));
                    }
                }
                crate::sketch::check(&who, &r.sketch)?;
                if !r.shape.is_empty() {
                    if let Some(why) = r.unshapeable() {
                        return Err(format!("{who}: {why}"));
                    }
                    shape_ok(&who, &self.roof_as_floor(r), Variable::of(self.type_layers("roof", &r.type_name)))?;
                }
                self.roof_pieces(r).map_err(|e| format!("{who}: {e}"))?;
                crate::framing::roof::check(self, r).map_err(|e| format!("{who}: {e}"))?;
            }
            Element::Sheet(sh) => {
                text(&who, "number", &sh.number)?;
                text(&who, "name", &sh.name)?;
                if sh.number.trim().is_empty() {
                    return Err(format!("{who}: a sheet needs a number"));
                }
                if !sheet_numbers.insert(sh.number.as_str()) {
                    return Err(format!("{who}: another sheet is already numbered `{}`", sh.number));
                }
                let Some(P2(width, height)) = sh.paper() else {
                    return Err(format!(
                        "{who}: size `{}` isn't a paper size: ISO A0–A4 or B1–B4, ARCH A–E or E1–E3, ANSI A–E, SUPER B, or width x height in mm, {MIN_PAPER} to {MAX_PAPER} a side",
                        sh.size
                    ));
                };
                if let Some((tb_name, [_, hi])) = self.title_block_of(sh).and_then(|(n, tb)| tb.drawing_area.map(|a| (n, a)))
                    && (hi.0 > width || hi.1 > height)
                {
                    return Err(format!(
                        "{who}: title block `{}` drawing area extends outside {width} × {height} mm paper on sheet {}",
                        tb_name, sh.number
                    ));
                }
                // The title block is drawn its standard's size in the bottom right corner, inside the border: paper
                // smaller than that would squeeze it until the sheet's name runs over its number. A sheet with none has
                // nothing there to squeeze.
                let definition = self.standard_definition();
                let m = self.standard_margins(&sh.size);
                let (least_width, least_height) = m.least_paper();
                if !sh.has_no_title_block() && (width < least_width - 1e-6 || height < least_height - 1e-6) {
                    let mm = |x: f64| (x * 100.0).round() / 100.0;
                    return Err(format!(
                        "{who} `{}`: paper {} x {} mm is too small for {}'s title block, {} x {} mm inside margins of {} mm left, {} mm \
                         right, {} mm top and {} mm bottom: make it at least {} mm wide and {} mm tall, or pick a named size",
                        sh.number,
                        mm(width),
                        mm(height),
                        definition.name,
                        mm(m.title_width),
                        mm(m.title_height),
                        mm(m.left),
                        mm(m.right),
                        mm(m.top),
                        mm(m.bottom),
                        mm(least_width),
                        mm(least_height),
                    ));
                }
                if !sh.title_block.is_empty() && !sh.has_no_title_block() && !self.title_blocks.contains_key(&sh.title_block) {
                    let there: Vec<&str> = self.title_blocks.keys().map(String::as_str).collect();
                    return Err(format!(
                        "{who}: there's no title block `{}` (the project has {}); `title_block` makes one, \"\" is the built-in one \
                         and `none` none at all",
                        sh.title_block,
                        if there.is_empty() { "none of its own".to_string() } else { there.join(", ") }
                    ));
                }
                crate::titleblock::check_values(&who, &sh.fields)?;
            }
            Element::Viewport(v) => {
                let Some(sheet) = self.sheet(v.sheet) else {
                    return Err(format!("{who}: {} {} isn't a sheet", self.cat(v.sheet), self.shown(v.sheet)));
                };
                let name = self.view_name(v.view).ok_or(format!(
                    "{who}: {} {} isn't a plan, a section, an elevation, a schedule or a 3D view",
                    self.cat(v.view),
                    self.shown(v.view)
                ))?;
                point(&who, v.at)?;
                if !(v.scale.is_finite() && (1.0..=100_000.0).contains(&v.scale)) {
                    return Err(format!("{who}: scale 1 : {} isn't between 1 : 1 and 1 : 100000", v.scale));
                }
                if let Some(n) = v.detail_number {
                    if n == 0 || !matches!(self.elements.get(v.view), Some(Element::Section(_))) {
                        return Err(format!("{who}: `detail_number` is a positive integer for a section viewport only"));
                    }
                    if !detail_numbers.insert((v.sheet, n)) {
                        return Err(format!("{who}: `detail_number` {n} is already used on sheet {}", sheet.number));
                    }
                }
                if !(v.angle.is_finite() && (0.0..360.0).contains(&v.angle)) {
                    return Err(format!("{who}: rotation {}° isn't between 0° and 360°", v.angle));
                }
                if let Some(other) = placed.insert(v.view, v.sheet) {
                    let number = self.sheet(other).map_or("", |s| s.number.as_str());
                    return Err(format!("{who}: {name} is on sheet {number} already; a view goes on one sheet"));
                }
            }
            Element::FramingMember(mb) => {
                text(&who, "key", &mb.key)?;
                if mb.key.trim().is_empty() {
                    return Err(format!("{who}: a framing member needs a key"));
                }
                if mb.key.chars().count() > 128 {
                    return Err(format!("{who}: its key is longer than 128 characters"));
                }
                for (what, p) in [("start", mb.start), ("end", mb.end)] {
                    for (axis, v) in ["x", "y", "z"].into_iter().zip(p) {
                        coord(&format!("{who} {what} {axis}"), v)?;
                    }
                }
                if mb.length() <= TOL {
                    return Err(format!("{who}: its start and end are in one place: it has no length"));
                }
                size(&format!("{who} width"), mb.width)?;
                size(&format!("{who} depth"), mb.depth)?;
                if !(1..=8).contains(&mb.plies) {
                    return Err(format!("{who}: `plies` is 1 to 8, not {}", mb.plies));
                }
                let unit = |what: &str, v: [f64; 3]| -> Result<[f64; 3], String> {
                    for (axis, c) in ["x", "y", "z"].into_iter().zip(v) {
                        coord(&format!("{who} {what} {axis}"), c)?;
                    }
                    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    if (len - 1.0).abs() > 1e-6 {
                        return Err(format!("{who}: `{what}` must be a unit vector, not {v:?} (its length is {len})"));
                    }
                    Ok(v)
                };
                let w = unit("width_axis", mb.width_axis)?;
                let d = unit("depth_axis", mb.depth_axis)?;
                let a = mb.axis();
                let len = mb.length();
                let a = [a[0] / len, a[1] / len, a[2] / len];
                let dot = |x: [f64; 3], y: [f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
                if dot(a, w).abs() > 1e-6 || dot(a, d).abs() > 1e-6 || dot(w, d).abs() > 1e-6 {
                    return Err(format!(
                        "{who}: its width and depth axes must be square to its axis and to each other (axis {a:?}, width {w:?}, depth {d:?})"
                    ));
                }
                if let Some(rho) = mb.density
                    && !(rho.is_finite() && rho >= 0.0)
                {
                    return Err(format!("{who}: density {rho} isn't a finite number of kg/m³ at or above zero"));
                }
                if !mb.material.trim().is_empty() && !self.materials.contains_key(&mb.material) {
                    let there: Vec<&str> = self.materials.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no material `{}` (there are: {})", mb.material, there.join(", ")));
                }
                if let Some(h) = mb.host
                    && !matches!(self.elements.get(h), Some(Element::Wall(_) | Element::Floor(_) | Element::Roof(_)))
                {
                    return Err(format!("{who}: its host {} isn't a wall, a floor or a roof", self.shown(h)));
                }
                if let Some(sys) = mb.system {
                    match self.elements.get(sys) {
                        Some(Element::FramingSystem(_)) => {}
                        Some(other) => return Err(format!("{who}: its system {} is a {}", self.shown(sys), other.category())),
                        None => return Err(format!("{who}: its system {sys} doesn't exist")),
                    }
                }
            }
            Element::FramingSystem(sys) => {
                text(&who, "name", &sys.name)?;
                if !sys.type_name.is_empty() && !self.types.framing_system.contains_key(&sys.type_name) {
                    let there: Vec<&str> = self.types.framing_system.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no Framing System type `{}` (there are: {})", sys.type_name, there.join(", ")));
                }
                if sys.host.is_some() && sys.path.is_some() {
                    return Err(format!("{who}: it has a host and a path; a system has one or the other"));
                }
                match (sys.kind, sys.host) {
                    (SystemKind::Wall, None) => {
                        return Err(format!("{who}: a wall system needs a wall as its `host`"));
                    }
                    (SystemKind::Wall, Some(h)) if !matches!(self.elements.get(h), Some(Element::Wall(_))) => {
                        return Err(format!("{who}: a wall system's host {} isn't a wall", self.shown(h)));
                    }
                    (SystemKind::Joists, Some(h)) if !matches!(self.elements.get(h), Some(Element::Floor(_))) => {
                        return Err(format!("{who}: a joist system's host {} isn't a floor", self.shown(h)));
                    }
                    (SystemKind::Rafters, Some(h)) if !matches!(self.elements.get(h), Some(Element::Roof(_))) => {
                        return Err(format!("{who}: a rafter system's host {} isn't a roof", self.shown(h)));
                    }
                    (SystemKind::Joists | SystemKind::Rafters, None) if sys.path.is_none() => {
                        return Err(format!("{who}: a {} system needs a host or a path", sys.kind.name()));
                    }
                    (SystemKind::Manual, Some(_)) => return Err(format!("{who}: a manual system has no host")),
                    (SystemKind::Manual, None) if sys.path.is_some() => return Err(format!("{who}: a manual system has no path")),
                    (_, Some(h)) if !self.elements.contains_key(h) => {
                        return Err(format!("{who}: its host {h} doesn't exist"));
                    }
                    _ => {}
                }
                if let Some([a, b]) = sys.path {
                    point(&format!("{who} path"), a)?;
                    point(&format!("{who} path"), b)?;
                    if a.dist(b) <= TOL {
                        return Err(format!("{who}: its path's ends are in one place"));
                    }
                }
                if let Some(at) = sys.at {
                    point(&format!("{who} at"), P2(at[0], at[1]))?;
                }
                if let Some([lo, hi]) = sys.envelope {
                    for (what, p) in [("envelope low", lo), ("envelope high", hi)] {
                        for (axis, v) in ["x", "y", "z"].into_iter().zip(p) {
                            coord(&format!("{who} {what} {axis}"), v)?;
                        }
                    }
                    if !(lo[0] < hi[0] && lo[1] < hi[1] && lo[2] < hi[2]) {
                        return Err(format!("{who}: its envelope runs from a low corner to a high one on every axis"));
                    }
                }
                if let Some(outline) = &sys.outline {
                    boundary(&format!("{who} outline"), outline)?;
                    openings(&who, outline, &sys.holes)?;
                } else if !sys.holes.is_empty() {
                    return Err(format!("{who}: holes need an `outline` to be cut out of"));
                }
                for (what, v) in [
                    ("spacing", sys.rule.spacing),
                    ("thickness", sys.rule.thickness),
                    ("depth", sys.rule.depth),
                    ("header_height", sys.rule.header_height),
                    ("length", sys.rule.length),
                    ("density", sys.rule.density),
                ] {
                    if let Some(v) = v
                        && !(v.is_finite() && v >= 0.0)
                    {
                        return Err(format!("{who}: the rule's `{what}` must be finite and at or above zero, not {v}"));
                    }
                }
                if let Some(v) = sys.rule.offset {
                    coord(&format!("{who} rule offset"), v)?;
                }
                if sys.rule.openings.as_ref().is_some_and(|o| o.len() > MAX_POINTS) {
                    return Err(format!("{who}: the rule's `openings` holds more than {MAX_POINTS} of them"));
                }
                let system_guid = self.guid(id);
                let mut listed = BTreeSet::new();
                let mut to_check = Vec::new();
                for (id, e) in self.elements.iter() {
                    if let Element::FramingMember(mb) = e
                        && mb.system == Some(system_guid)
                    {
                        to_check.push((id, mb));
                    }
                }
                for g in &sys.members {
                    if !listed.insert(*g) {
                        return Err(format!("{who}: its `members` names {} twice", self.shown(*g)));
                    }
                    let Some(id) = self.elements.id(*g) else {
                        return Err(format!("{who}: its member {} doesn't exist", self.shown(*g)));
                    };
                    match self.elements.get(id) {
                        Some(Element::FramingMember(mb)) if mb.system == Some(system_guid) => {}
                        Some(Element::FramingMember(_)) => {
                            return Err(format!("{who}: {} is listed as its member but belongs to another system", self.shown(*g)));
                        }
                        Some(other) => {
                            return Err(format!("{who}: its member {} is a {}", self.shown(*g), other.category()));
                        }
                        None => return Err(format!("{who}: its member {} is gone", self.shown(*g))),
                    }
                }
                let mut keys = BTreeSet::new();
                for (id, mb) in to_check {
                    if !listed.contains(&self.guid(id)) {
                        return Err(format!("{who}: member {} of it isn't in its `members`", self.shown(id)));
                    }
                    if !keys.insert(mb.key.as_str()) {
                        return Err(format!("{who}: two of its members have the key `{}`", mb.key));
                    }
                }
            }
            Element::Tag(t) => {
                let Some(host) = self.elements.get(t.host) else {
                    return Err(format!("{who}: element {} doesn't exist", t.host));
                };
                if let Some(v) = t.view {
                    // A plan view of its host's level, or a detail (callout) of one of that level's plans.
                    let level = self.level_of(e);
                    let detail = matches!(self.elements.get(v), Some(Element::DetailView(_)))
                        && level.is_some_and(|l| self.plan_level(v).is_some_and(|p| self.same(p, l)));
                    if !detail && level.and_then(|l| self.plan_view_of(v, l)).is_none() {
                        return Err(format!("{who}: view {} isn't a plan view of its host's level, or a detail of one", self.shown(v)));
                    }
                }
                // A door or window whose wall is gone is the wall's to complain of; anything else needs a place in a plan.
                if !matches!(host, Element::Door(_) | Element::Window(_)) && self.anchor(t.host).is_none() {
                    return Err(format!(
                        "{who}: tags name what has a place in a plan (doors, windows, walls, columns, floors, rooms and the like), not {} {}",
                        host.category(),
                        t.host
                    ));
                }
                if let Some(label) = &t.label {
                    let cat = host.category();
                    let fields = crate::schedule::fields(self, cat);
                    if !fields.iter().any(|(name, _)| name == label) {
                        let names: Vec<String> = fields.into_iter().map(|(name, _)| name).collect();
                        return Err(format!("{who}: {cat} {} has no field `{label}`; its fields are: {}", t.host, names.join(", ")));
                    }
                }
                point(&format!("{who} offset"), t.offset)?;
            }
        }
        Ok(())
    }

    /// The elements of category `cat`, one of [`crate::derived::RARE`], in order of id: from the lookup when it is made,
    /// else from among every element.
    pub fn rare(&self, cat: &str) -> Vec<Id> {
        match self.derived.made(&self.elements) {
            Some(look) if crate::derived::RARE.contains(&cat) => look.rare(cat).collect(),
            _ => self.elements.iter().filter(|(_, e)| e.category() == cat).map(|(id, _)| *id).collect(),
        }
    }

    /// What its elements point at, looked up the other way, and its walls: kept with it, and brought up to date from the
    /// model it was copied from by what changed.
    pub fn lookup(&self) -> Arc<crate::derived::Lookup> {
        self.derived.lookup(&self.elements)
    }

    /// The tile index of its walls and runs, kept with it until its elements or its types change.
    pub(crate) fn wall_index(&self) -> Arc<walls::Index> {
        let index = self.derived.index(&self.elements, &self.types, || walls::Index::new(self), |parent, ids| parent.updated(self, ids));
        // Its twin, which tests hold it to: the index made of every element.
        #[cfg(test)]
        assert!(index.same(&walls::Index::new(self)), "the walls' index brought up to date isn't the one made of every element");
        index
    }

    /// What changed from `before` to this model: the elements a command added, changed or removed, when it changed nothing
    /// else (no type, material, family, setting or other entry of the project), and this model is the one it made of
    /// `before`; else everything.
    pub fn changed_since(&self, before: &Model) -> Changed {
        if !self.same_settings(before) {
            return Changed::All;
        }
        self.elements.changed_since(&before.elements)
    }

    /// What changed from `before` to this model, exactly: the elements that differ (made, changed, removed, or given another GUID),
    /// and whether anything but the elements and the ids still to give did. Where [`Model::changed_since`] can only say
    /// "everything", every element is compared: a person's undo needs the exact list (`Session::undo_own`).
    pub fn diff(&self, before: &Model) -> (BTreeSet<Id>, bool) {
        let candidates: BTreeSet<Id> = match self.elements.changed_since(&before.elements) {
            Changed::Ids(ids) => ids,
            Changed::All => self.elements.keys().chain(before.elements.keys()).copied().collect(),
        };
        let differ = |id: &Id| self.elements.get(*id) != before.elements.get(*id) || self.elements.guid(*id) != before.elements.guid(*id);
        (candidates.into_iter().filter(differ).collect(), !self.same_settings(before))
    }

    /// Whether everything but the elements and the ids still to give is the same in both. Every field is named, so a new
    /// one must say how it compares.
    pub(crate) fn same_settings(&self, o: &Model) -> bool {
        let Model {
            format,
            name,
            uid,
            units,
            decimals,
            signs,
            rounding,
            display,
            language,
            room_area,
            halftone,
            next_id: _,
            types,
            materials,
            images,
            pdfs,
            clouds,
            cads,
            families,
            parameters,
            dictionaries,
            parameter_map,
            view_filters,
            view_templates,
            phases,
            phase_filters,
            phase_overrides,
            option_sets,
            line_weights,
            standard,
            standards,
            adopt_dimension_types,
            codes,
            building_code: _,
            stair_rules: _,
            building_codes: _,
            object_styles,
            line_patterns,
            line_styles,
            fill_patterns,
            region_types,
            text_types,
            dimension_types,
            spot_coordinate_types,
            spot_elevation_types,
            level_types,
            section_types,
            elevation_types,
            grid_types,
            detail_groups,
            model_groups,
            title_blocks,
            title_values,
            reinforcement,
            print_sets,
            publish_sets,
            voltages,
            distribution_systems,
            wire_types,
            georeference,
            spatial_guids,
            pinned,
            demand_factors,
            coordinates,
            classification,
            elements: _,
            library,
            loaded,
            derived: _,
            code_cache: _,
        } = self;
        *format == o.format
            && *name == o.name
            && *uid == o.uid
            && *units == o.units
            && *decimals == o.decimals
            && *signs == o.signs
            && *rounding == o.rounding
            && *display == o.display
            && *language == o.language
            && *room_area == o.room_area
            && *halftone == o.halftone
            && *types == o.types
            && *materials == o.materials
            && *images == o.images
            && *pdfs == o.pdfs
            && *clouds == o.clouds
            && *cads == o.cads
            && *families == o.families
            && *parameters == o.parameters
            && *dictionaries == o.dictionaries
            && *parameter_map == o.parameter_map
            && *view_filters == o.view_filters
            && *view_templates == o.view_templates
            && *phases == o.phases
            && *phase_filters == o.phase_filters
            && *phase_overrides == o.phase_overrides
            && *option_sets == o.option_sets
            && *line_weights == o.line_weights
            && *standard == o.standard
            && *standards == o.standards
            && *adopt_dimension_types == o.adopt_dimension_types
            && *codes == o.codes
            && *object_styles == o.object_styles
            && *line_patterns == o.line_patterns
            && *line_styles == o.line_styles
            && *fill_patterns == o.fill_patterns
            && *region_types == o.region_types
            && *text_types == o.text_types
            && *dimension_types == o.dimension_types
            && *spot_coordinate_types == o.spot_coordinate_types
            && *spot_elevation_types == o.spot_elevation_types
            && *level_types == o.level_types
            && *section_types == o.section_types
            && *elevation_types == o.elevation_types
            && *grid_types == o.grid_types
            && *detail_groups == o.detail_groups
            && *model_groups == o.model_groups
            && *title_blocks == o.title_blocks
            && *title_values == o.title_values
            && *reinforcement == o.reinforcement
            && *print_sets == o.print_sets
            && *publish_sets == o.publish_sets
            && *voltages == o.voltages
            && *distribution_systems == o.distribution_systems
            && *wire_types == o.wire_types
            && *georeference == o.georeference
            && *spatial_guids == o.spatial_guids
            && *pinned == o.pinned
            && *demand_factors == o.demand_factors
            && *coordinates == o.coordinates
            && *classification == o.classification
            && *library == o.library
            && loaded.len() == o.loaded.len()
            && loaded.iter().zip(&o.loaded).all(|((a, x), (b, y))| a == b && Arc::ptr_eq(x, y))
    }

    pub(super) fn cat(&self, id: impl Key) -> &'static str {
        self.elements.get(id).map_or("element", Element::category)
    }
}
