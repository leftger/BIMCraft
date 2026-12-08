#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// What the palette shows and edits: the selection, or, while its filter is on one of the selection's categories, the part of the
    /// selection of that category. The selection itself stays as it is.
    pub(crate) fn palette_ids(&self) -> Vec<Id> {
        let m = &self.session.model;
        let narrowed = match &self.palette_filter {
            Some((category, picked_for)) if *picked_for == self.selection => {
                self.selection.iter().copied().filter(|id| m.elements.get(id).is_some_and(|e| e.category() == *category)).collect()
            }
            _ => Vec::new(),
        };
        if narrowed.is_empty() { self.selection.clone() } else { narrowed }
    }

    /// What `element_json` says of each of `ids`, kept for the model it was found in: the palette reads it every frame, and a
    /// component's room costs its level's room boundaries. What isn't kept yet is found together, among one `Rooms`; of a
    /// model other than the window's (a copy a frame took before a change), found and not kept.
    pub(crate) fn elements_json(&self, model: &Model, ids: &[Id]) -> Vec<Arc<Value>> {
        let rooms = Rooms::new(model);
        let found = |id: &Id| Arc::new(element_json_with(model, *id, &rooms));
        let current = &self.session.model;
        let kept = self.palette_json.try_borrow_mut().ok().filter(|_| std::ptr::eq(model, Arc::as_ptr(current)));
        let Some(mut kept) = kept else { return ids.iter().map(found).collect() };
        if !kept.as_ref().is_some_and(|(m, _)| std::ptr::eq(m.as_ptr(), Arc::as_ptr(current))) {
            *kept = None;
        }
        let (_, json) = kept.get_or_insert_with(|| (Arc::downgrade(current), HashMap::new()));
        ids.iter().map(|id| Arc::clone(json.entry(*id).or_insert_with(|| found(id)))).collect()
    }

    /// The selection's categories and how many of each.
    pub(super) fn selection_categories(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for e in self.selection.iter().filter_map(|id| self.session.model.elements.get(id)) {
            *counts.entry(e.category()).or_insert(0) += 1;
        }
        counts
    }

    pub(crate) fn subject(&self) -> Subject {
        let m = &self.session.model;
        if matches!(self.sketch.as_ref().map(|sk| sk.of), Some(crate::sketch::Of::Region { .. })) {
            return Subject::New("region");
        }
        let ids = self.palette_ids();
        match (ids.as_slice(), &self.tool, self.sheet) {
            (&[id], _, _) => Subject::Element(id),
            ([_, _, ..], _, _) => {
                let categories: BTreeSet<&'static str> = ids.iter().filter_map(|id| m.elements.get(id)).map(|e| e.category()).collect();
                match categories.first() {
                    Some(c) if categories.len() == 1 => Subject::Elements(c),
                    _ => Subject::Mixed(ids.len()),
                }
            }
            ([], Tool::Wall(_), _) => Subject::New("wall"),
            ([], Tool::Door, _) => Subject::New("door"),
            ([], Tool::Window, _) => Subject::New("window"),
            ([], Tool::Room, _) => Subject::New("room"),
            ([], Tool::Level, _) => Subject::New("level"),
            ([], Tool::Grid(_), _) => Subject::New("grid"),
            ([], Tool::Dimension(..) | Tool::Angular(_) | Tool::Round(..), _) => Subject::New("dimension"),
            ([], Tool::Text, _) => Subject::New("text"),
            ([], Tool::DetailLine(_), _) => Subject::New("line"),
            ([], Tool::Spot | Tool::SpotSlope, _) => Subject::New("spot"),
            ([], Tool::SpotCoordinate(_), _) => Subject::New("spotcoordinate"),
            ([], Tool::Tag, _) => Subject::New("tag"),
            ([], Tool::Section(_), _) => Subject::New("section"),
            ([], Tool::Elevation, _) => Subject::New("elevation"),
            ([], Tool::Camera(_), _) => Subject::View3D,
            ([], Tool::Column, _) => Subject::New("column"),
            ([], Tool::Run(category, _) | Tool::Stand(category), _) => Subject::New(category),
            ([], Tool::Component | Tool::Fixture(_), _) => Subject::New("component"),
            ([], Tool::Stair(_), _) => Subject::New("stair"),
            ([], Tool::Ramp(_), _) => Subject::New("ramp"),
            ([], Tool::Railing(_), _) => Subject::New("railing"),
            ([], Tool::Roof | Tool::ExtrusionRoof(_), _) => Subject::New("roof"),
            ([], Tool::Dormer, _) => Subject::New("wall"),
            ([], Tool::Floor, _) => Subject::New("floor"),
            ([], Tool::Ceiling, _) => Subject::New("ceiling"),
            ([], Tool::Shaft(_), _) => Subject::New("shaft"),
            ([], Tool::Mass(_), _) => Subject::New("mass"),
            // A section's or an elevation's view shows its own parameters.
            ([], _, Sheet::Section(id) | Sheet::Paper(id)) => Subject::Element(id),
            // A Callout opened as a plan or a section shows its own parameters, not its level's or its parent's.
            ([], _, Sheet::Plan(id)) if matches!(self.session.model.elements.get(id), Some(Element::DetailView(_))) => Subject::Element(id),
            // Modify, and the tools that pick walls rather than place anything: the view.
            ([], _, Sheet::Plan(level)) => Subject::Plan(level),
            ([], _, Sheet::Ceiling(_)) => Subject::CeilingPlan,
            ([], _, Sheet::View3D) => Subject::View3D,
            // A family document's Properties are its own (`family_properties`).
            ([], _, Sheet::Schedule(_) | Sheet::Table(_) | Sheet::Family(..)) => Subject::Schedule,
        }
    }

    /// The type the elements the palette shows share, if they do.
    pub(super) fn shared_type(&self, m: &Model) -> Option<String> {
        let names: BTreeSet<String> =
            self.elements_json(m, &self.palette_ids()).iter().filter_map(|j| j["type"].as_str().map(String::from)).collect();
        if names.len() == 1 { names.into_iter().next() } else { None }
    }

    /// The family and type of the components the palette shows, while they share them; with none selected,
    /// the Component tool's.
    pub(crate) fn component_type(&self) -> Option<(String, String)> {
        let m = &self.session.model;
        if self.selection.is_empty() {
            return self.placing();
        }
        let types: BTreeSet<(String, String)> = self
            .palette_ids()
            .iter()
            .map(|id| match m.elements.get(id) {
                Some(Element::Component(c)) => Some((c.family.clone(), c.type_name.clone())),
                Some(Element::Annotation(a)) => Some((a.family.clone(), a.type_name.clone())),
                _ => None,
            })
            .collect::<Option<_>>()?;
        if types.len() == 1 { types.into_iter().next() } else { None }
    }

    /// The type Edit Type opens: its category, its name, and the selected elements on it.
    pub(crate) fn type_subject(&self) -> Option<(&'static str, String, Vec<Id>)> {
        let m = &self.session.model;
        if let Some(sk) = &self.sketch {
            match sk.of {
                crate::sketch::Of::Region { .. } => return Some(("region", sk.region.0.clone(), Vec::new())),
                crate::sketch::Of::Edit(id) => {
                    if let Some(Element::FilledRegion(r)) = m.elements.get(id) {
                        return Some(("region", r.type_name.clone(), vec![id]));
                    }
                }
                _ => {}
            }
        }
        let category = match self.subject() {
            Subject::Element(id) => m.elements.get(id)?.category(),
            Subject::Elements(category) | Subject::New(category) => category,
            Subject::Mixed(_) | Subject::Plan(_) | Subject::CeilingPlan | Subject::View3D | Subject::Schedule => return None,
        };
        let ids = self.palette_ids();
        if category == "component" {
            return self.component_type().map(|(_, ty)| (category, ty, ids));
        }
        // A door or window of a family: that family's type.
        if let Some((_, ty)) = self.opening_pair(m, self.subject(), category) {
            return Some((category, ty, ids));
        }
        let name = match ids.is_empty() {
            false => self.shared_type(m),
            true => self.types.get(category).cloned().or_else(|| m.default_type(category).map(String::from)),
        };
        Some((category, name?, ids))
    }

    /// The family and type a door or window is of: the selected ones', while they share them; with none selected, what the tool places.
    /// None for one of the project's own types.
    pub(super) fn opening_pair(&self, m: &Model, subject: Subject, category: &str) -> Option<(String, String)> {
        let of = |id: &Id| {
            m.elements.get(id).filter(|e| e.category() == category).and_then(|e| e.family().map(|(f, t)| (f.to_string(), t.to_string())))
        };
        match subject {
            Subject::Element(id) => of(&id),
            Subject::Elements(_) => {
                let pairs: BTreeSet<Option<(String, String)>> = self.palette_ids().iter().map(of).collect();
                if pairs.len() == 1 { pairs.into_iter().next().flatten() } else { None }
            }
            Subject::New(c) if c == category => {
                let (family, ty) = self.opening_pick(category);
                family.zip(ty)
            }
            _ => None,
        }
    }

    /// The family and type the Door or Window tool places: the ones picked, while the project still has them, else the project's usual
    /// door or window of a family, else its own default type.
    pub(crate) fn opening_pick(&self, category: &str) -> (Option<String>, Option<String>) {
        let m = &self.session.model;
        if let Some(ty) = self.types.get(category) {
            match self.opening_families.get(category) {
                Some(f) if m.families.get(f).is_some_and(|x| x.types.contains_key(ty)) => return (Some(f.clone()), Some(ty.clone())),
                None if m.type_names(category).contains(&ty.as_str()) => return (None, Some(ty.clone())),
                _ => {}
            }
        }
        match m.default_family(category) {
            Some((f, ty)) => (Some(f.to_string()), Some(ty.to_string())),
            None => (None, m.default_type(category).map(String::from)),
        }
    }

    pub(crate) fn edit_type(&mut self) {
        if let Some((category, name, elements)) = self.type_subject() {
            if category == "region" {
                self.fill_patterns_dialog = Some(crate::fillpatterns::FillPatternsDialog::edit(&self.session.model, &name, elements));
                return;
            }
            if category == "text" {
                self.text_type_dialog = Some(crate::notes::TextTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "dimension" {
                self.dimension_type_dialog = Some(crate::dimtypes::DimensionTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "spotcoordinate" {
                self.spot_type_dialog = Some(crate::spots::SpotTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "spot" {
                self.spot_elevation_type_dialog =
                    Some(crate::leveltypes::SpotElevationTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "level" {
                self.level_type_dialog = Some(crate::leveltypes::LevelTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "section" {
                self.section_type_dialog = Some(crate::sectiontypes::SectionTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "elevation" {
                self.elevation_type_dialog = Some(crate::sectiontypes::ElevationTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            if category == "grid" {
                self.grid_type_dialog = Some(crate::gridtypes::GridTypeDialog::new(&self.session.model, name, elements));
                return;
            }
            // A Framing System with no type yet (one made before types were given) takes one before its type is edited, so the
            // dialog never opens on an empty name and OK never hands `type` a nameless type.
            if category == "framingsystem" && name.trim().is_empty() {
                let Some(sys_type) = self.ensure_system_type() else { return };
                for id in &elements {
                    self.run("framing_system", json!({"id": id, "type": sys_type}));
                }
                self.edit_type();
                return;
            }
            let pair = if category == "component" {
                self.component_type()
            } else {
                self.opening_pair(&self.session.model, self.subject(), category)
            };
            match pair {
                Some((family, ty)) => {
                    self.family_dialog = Some(FamilyDialog::new(&self.session.model, family, ty, elements, self.show_units))
                }
                None => self.type_dialog = Some(TypeDialog::new(&self.session.model, category, name, elements, self.show_units)),
            }
        }
    }

    pub(crate) fn properties(&mut self, ui: &mut Ui) {
        if self.roof_edge_edit.is_some() {
            self.roof_edge_properties(ui);
            return;
        }
        if self.roof_edge_launcher(ui) {
            return;
        }
        if self.editing_roof_profile() {
            ui.heading(t("Roof Profile"));
            self.roof_profile_coordinates(ui);
            return;
        }
        // A new selection starts the filter over.
        if self.palette_filter.as_ref().is_some_and(|(_, picked_for)| *picked_for != self.selection) {
            self.palette_filter = None;
        }
        // Site's points, picked in a view, are no elements: their own Properties.
        if let Some(p) = self.selected_point() {
            self.point_properties(ui, p);
            return;
        }
        // Views picked in the Project Browser, several of them: what they share.
        if self.selection.is_empty() && self.browser_picked.len() > 1 {
            self.picked_views_properties(ui);
            return;
        }
        let model = Arc::clone(&self.session.model);
        let subject = self.subject();
        // A camera view picked on a plan: its Properties are its camera's, the same panel the 3D tab shows for it.
        let camera_view = match subject {
            Subject::Element(id) => matches!(model.elements.get(id), Some(Element::View3D(v)) if v.camera.is_some()),
            _ => false,
        };
        let active_3d = self.active_3d();
        // A group's member, Tab-selected outside Edit Group of it, is its group type's: only its values of the parameters that
        // vary by group instance change here, the rest greyed.
        let group_scope = self.session.group_scope();
        let held = bimcraft_core::groups::held(&model, &self.selection, group_scope.as_ref());
        ui.add_enabled_ui(held.is_none(), |ui| self.type_selector(ui, &model, subject));
        self.held_by_others(ui);
        let (filter, ids, rows) = match subject {
            Subject::Element(id) => match model.elements.get(id) {
                Some(e) => (
                    format!("{} (1)", lang::category(e.category(), true)),
                    vec![id],
                    if camera_view { &[][..] } else { rows(e.category()) },
                ),
                None => return,
            },
            Subject::Elements(category) => {
                let ids = self.palette_ids();
                (format!("{} ({})", lang::category(category, true), ids.len()), ids, rows(category))
            }
            Subject::Mixed(n) => (tf("Multiple Categories ({})", &[&n.to_string()]), Vec::new(), &[][..]),
            Subject::New(category) => (tf("New {}", &[&lang::category(category, true)]), Vec::new(), &[][..]),
            Subject::Plan(level) => {
                let rows = match self.session.model.plan_view(level) {
                    Some(v) if v.parent.is_some() => PLAN_DEPENDENT,
                    Some(_) => PLAN_VIEW,
                    None => PLAN,
                };
                (self.view_title(Sheet::Plan(level)), vec![level], rows)
            }
            Subject::CeilingPlan | Subject::View3D | Subject::Schedule => (self.view_title(self.sheet), Vec::new(), &[][..]),
        };
        let categories = self.selection_categories();
        ui.horizontal(|ui| {
            if categories.len() < 2 {
                ui.label(&filter);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(self.type_subject().is_some(), Button::new(t("Edit Type"))).clicked() {
                    self.edit_type();
                }
                // Of several categories, the filter is a drop-down of them, as Revit's is: one picked is what the palette shows
                // and edits, the selection staying as it is.
                if categories.len() > 1 {
                    let all = tf("Multiple Categories ({})", &[&self.selection.len().to_string()]);
                    let mut pick = None;
                    ComboBox::from_id_salt("properties-filter").selected_text(&filter).width(ui.available_width()).show_ui(ui, |ui| {
                        if ui.selectable_label(self.palette_filter.is_none(), &all).clicked() {
                            pick = Some(None);
                        }
                        for (&category, n) in &categories {
                            let on = self.palette_filter.as_ref().is_some_and(|(c, _)| *c == category);
                            if ui.selectable_label(on, format!("{} ({n})", lang::category(category, true))).clicked() {
                                pick = Some(Some(category));
                            }
                        }
                    });
                    if let Some(category) = pick {
                        self.palette_filter = category.map(|c| (c, self.selection.clone()));
                    }
                }
            });
        });
        ui.add_space(4.0);
        if let Some(name) = held.and_then(|g| model.elements.get(g)).and_then(bimcraft_core::groups::instance).map(|i| i.type_name) {
            ui.add(egui::Label::new(tf(
                "A member of group {}: only the parameters that vary by group instance change here. The rest change in Edit Group.",
                &[name],
            )))
            .on_hover_text(t(crate::parameters::GROUP_VALUES_TIP));
            ui.add_space(4.0);
        }
        ui.add_enabled_ui(held.is_none(), |ui| {
            if let Subject::Element(id) = subject {
                self.connected_finishes(ui, &model, id);
            }
            self.curtain_part_panel(ui, &model);
            self.framing_member_panel(ui, &model);
            self.framing_edits_note(ui, &model);
            self.railing_part_panel(ui, &model);
            self.layer_picture(ui, &model);
            self.opening_picker(ui, &model);
            self.floor_slope(ui, &model);
            self.sketch_slope(ui);
            self.sketch_pick(ui);
            if !ids.is_empty() {
                self.parameters(ui, &model, &ids, rows);
                if let Subject::Element(id) = subject {
                    self.stair_turns(ui, &model, id);
                    self.stair_flights(ui, &model, id);
                    self.ramp_flights(ui, &model, id);
                    self.ties(ui, &model, id);
                }
                self.component_parameters(ui, &model, &ids);
                self.panel_parameters(ui, &model, &ids);
                self.circuit_parameters(ui, &model, &ids);
            }
        });
        if !ids.is_empty() {
            self.project_parameters(ui, &model, &ids, held.is_some());
            ui.add_enabled_ui(held.is_none(), |ui| {
                self.sheet_title_block(ui, &model, &ids);
                self.viewport_rotation(ui, &model, &ids);
                self.element_phasing(ui, &model, &ids);
            });
        }
        if subject == Subject::Schedule {
            self.schedule_parameters(ui);
        }
        // A camera view picked on a plan: its camera's properties, bound to it rather than to the 3D tab's view.
        if camera_view && let Subject::Element(id) = subject {
            self.camera_properties(ui, Some(id));
        }
        // A 3D view on a sheet: where it looks from, too; a camera view's azimuth and elevation mean nothing, so its name only.
        if let Subject::Element(id) = subject
            && let Some(bimcraft_core::model::Element::Viewport(vp)) = model.elements.get(id)
            && let Some(bimcraft_core::model::Element::View3D(v)) = model.elements.get(vp.view)
        {
            let view_rows = if v.camera.is_some() { VIEW3D_CAMERA } else { self::rows("view3d") };
            self.parameters(ui, &model, &[model.elements.id(vp.view).unwrap_or_default()], view_rows);
        }
        // A view's graphics: the template it follows, and its overrides.
        let view_shown = matches!(subject, Subject::Plan(_) | Subject::CeilingPlan | Subject::View3D)
            || matches!(subject, Subject::Element(id) if matches!(model.elements.get(id), Some(Element::DetailView(_))))
            || (matches!(subject, Subject::Element(_)) && self.selection.is_empty() && matches!(self.sheet, Sheet::Section(_)));
        if subject == Subject::View3D {
            self.camera_properties(ui, active_3d);
            self.section_box_properties(ui);
            self.background_properties(ui);
        }
        if view_shown {
            self.graphics_properties(ui);
            if !matches!(subject, Subject::CeilingPlan) {
                self.underlay_properties(ui);
            }
            self.phasing_properties(ui);
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Min), apply);
    }

    /// Several views picked in the Project Browser: of one kind, its parameters, those they share filled in and a change
    /// made to all of them; of several, how many of each.
    pub(super) fn picked_views_properties(&mut self, ui: &mut Ui) {
        let model = Arc::clone(&self.session.model);
        // Each one's kind, as the palette names it, its element and its rows.
        let mut kinds: BTreeMap<&'static str, (Vec<Id>, Vec<&'static [Row]>)> = BTreeMap::new();
        let mut other = 0;
        for pick in &self.browser_picked {
            let (kind, id, rows): (&'static str, Option<Id>, &'static [Row]) = match *pick {
                crate::browser::Pick::View(Sheet::Plan(id)) => match model.elements.get(id) {
                    Some(Element::DetailView(_)) => (msg!("Callouts"), Some(id), rows("detail")),
                    _ => match model.plan_view(id) {
                        Some(v) if v.parent.is_some() => (msg!("Floor Plans"), Some(id), PLAN_DEPENDENT),
                        Some(_) => (msg!("Floor Plans"), Some(id), PLAN_VIEW),
                        None => (msg!("Floor Plans"), Some(id), PLAN),
                    },
                },
                crate::browser::Pick::View(Sheet::Ceiling(id)) => (msg!("Ceiling Plans"), Some(id), &[]),
                crate::browser::Pick::View(Sheet::Section(id)) => match model.elements.get(id).map(|e| e.category()) {
                    Some("elevation") => (msg!("Elevations"), Some(id), rows("elevation")),
                    Some("detail") => (msg!("Callouts"), Some(id), rows("detail")),
                    _ => (msg!("Sections"), Some(id), rows("section")),
                },
                crate::browser::Pick::View(Sheet::Paper(id)) => (msg!("Sheets"), Some(id), rows("sheet")),
                crate::browser::Pick::View(Sheet::Table(id)) => (msg!("Schedules"), Some(id), rows("schedule")),
                crate::browser::Pick::View3D(Some(id)) => (msg!("3D Views"), Some(id), rows("view3d")),
                _ => (msg!("Schedules"), None, &[]),
            };
            match id {
                Some(id) => {
                    let entry = kinds.entry(kind).or_default();
                    entry.0.push(id);
                    entry.1.push(rows);
                }
                None => other += 1,
            }
        }
        let n = self.browser_picked.len();
        if kinds.len() != 1 || other > 0 {
            ui.label(tf("Multiple Categories ({})", &[&n.to_string()]));
            ui.add_space(4.0);
            for (kind, (ids, _)) in &kinds {
                ui.label(RichText::new(format!("{} ({})", t(kind), ids.len())).color(pal().muted));
            }
            return;
        }
        let Some((kind, (ids, all_rows))) = kinds.into_iter().next() else { return };
        ui.label(format!("{} ({})", t(kind), ids.len()));
        ui.add_space(4.0);
        // The rows every one of them has: a level's own plan and a plan view share most, not their level's.
        let first = all_rows.first().copied().unwrap_or_default();
        let shared: Vec<Row> = first.iter().copied().filter(|r| all_rows.iter().all(|rs| rs.iter().any(|o| o.1 == r.1))).collect();
        if !shared.is_empty() {
            self.parameters(ui, &model, &ids, &shared);
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Min), apply);
    }

    /// The layers of the type the palette shows, drawn to their thicknesses in their materials' colours: a wall's from its exterior
    /// face to its interior one with its location line, where a click sets the line nearest it; a floor's, a roof's or a ceiling's
    /// from the top down. Without layers, a type is one layer of its thickness.
    pub(super) fn layer_picture(&mut self, ui: &mut Ui, model: &Model) {
        let Some((category, name, ids)) = self.type_subject() else { return };
        let Some((.., thickness, layers)) = model.layered_types().find(|(c, n, ..)| *c == category && *n == name) else { return };
        // A curtain wall has no layers, only its panels and mullions, and stands on a face its pattern's editor doesn't move.
        if category == "wall" && model.types.wall.get(&name).is_some_and(|w| w.curtain.is_some()) {
            return;
        }
        if !LAYERED.contains(&category) || thickness.is_nan() || thickness <= 0.0 {
            return;
        }
        let colour = |l: &Layer| model.materials.get(&l.material).map(|m| egui::Color32::from_rgb(m.color[0], m.color[1], m.color[2]));
        let bands: Vec<(egui::Color32, f64)> = match layers {
            [] => vec![(pal().control, thickness)],
            layers => layers.iter().map(|l| (colour(l).unwrap_or(pal().control), l.thickness)).collect(),
        };
        let wall = category == "wall";
        let sense = if wall && !ids.is_empty() { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), if wall { 40.0 } else { 64.0 }), sense);
        let label = t(if wall { msg!("Wall layers") } else { msg!("Layers, top down") });
        r.widget_info(|| WidgetInfo::labeled(if wall { WidgetType::Button } else { WidgetType::Label }, true, label));
        let p = ui.painter();
        let ink = Stroke::new(1.0, pal().icon);
        let mut at = 0.0;
        for (fill, t) in &bands {
            let (a, b) = ((at / thickness) as f32, ((at + t) / thickness) as f32);
            let band = match wall {
                true => Rect::from_x_y_ranges(rect.left() + a * rect.width()..=rect.left() + b * rect.width(), rect.y_range()),
                false => Rect::from_x_y_ranges(rect.x_range(), rect.top() + a * rect.height()..=rect.top() + b * rect.height()),
            };
            p.rect(band, 0.0, *fill, ink, StrokeKind::Inside);
            at += t;
        }
        if !wall {
            return;
        }
        // The line the selected walls share, dashed where it runs; a click puts it at the line nearest.
        let depth = |loc: Location| bimcraft_core::walls::depth(thickness, layers, loc);
        let x = |d: f64| rect.left() + (d / thickness) as f32 * rect.width();
        let json = self.elements_json(model, &ids);
        let shared: Vec<Location> = json.iter().map(|j| j["location"].as_str().and_then(Location::from_name).unwrap_or_default()).collect();
        if let Some(&loc) = shared.first().filter(|l| shared.iter().all(|m| m == *l)) {
            let line = [pos2(x(depth(loc)), rect.top() - 3.0), pos2(x(depth(loc)), rect.bottom() + 3.0)];
            p.extend(Shape::dashed_line(&line, Stroke::new(2.0, pal().accent_ink), 4.0, 3.0));
            ui.label(RichText::new(tf("Location line: {}", &[t(loc.label())])).color(pal().muted));
        }
        // That the picture is one to click, said under it as well as on hover.
        ui.label(RichText::new(t("Click to define location line")).small().color(pal().muted));
        let r = r.on_hover_text(t("Click where the location line should run"));
        if r.clicked()
            && let Some(at) = r.interact_pointer_pos()
        {
            let d = f64::from((at.x - rect.left()) / rect.width()) * thickness;
            let near = Location::ALL.into_iter().min_by(|a, b| (depth(*a) - d).abs().total_cmp(&(depth(*b) - d).abs()));
            if let Some(loc) = near {
                self.run("modify", json!({"ids": ids, "location": loc.name()}));
            }
        }
    }

    /// Which way the doors the palette shows open, as four plans of a door in its wall: as placed, its hand flipped, its facing
    /// flipped, both. The one they share is lit; a click sets their `flip_hand` and `flip_facing` to another.
    pub(super) fn opening_picker(&mut self, ui: &mut Ui, model: &Model) {
        let Some(("door", _, ids)) = self.type_subject() else { return };
        // A door whose leaves slide, fold or stay put has no Opens positions to pick from.
        let ids: Vec<Id> = ids
            .into_iter()
            .filter(|id| model.elements.get(*id).and_then(|e| model.opening_flips(e)).is_some_and(|flips| flips.any()))
            .collect();
        if ids.is_empty() {
            return;
        }
        let flag = |j: &Value, key: &str| j[key].as_bool().unwrap_or(false);
        let now: Vec<(bool, bool)> =
            self.elements_json(model, &ids).iter().map(|j| (flag(j, "flip_hand"), flag(j, "flip_facing"))).collect();
        let shared = now.first().copied().filter(|f| now.iter().all(|g| g == f));
        ui.label(RichText::new(t("Opens")).strong());
        let mut pick = None;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 3.0 * ui.spacing().item_spacing.x) / 4.0;
            for (label, hand, facing) in [
                (msg!("As placed"), false, false),
                (msg!("Flipped hand"), true, false),
                (msg!("Flipped facing"), false, true),
                (msg!("Flipped both"), true, true),
            ] {
                let (rect, r) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
                let on = shared == Some((hand, facing));
                r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, t(label)));
                let p = ui.painter();
                let (fill, edge) = if on { (pal().select_fill, pal().accent) } else { (pal().surface, pal().border) };
                p.rect(rect, 4.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
                // The wall across the tile with its opening in the middle; the leaf from its hinge and the arc it sweeps.
                let ink = Stroke::new(1.5, if on { pal().accent_ink } else { pal().icon });
                let (c, half) = (rect.center(), (w * 0.2).min(10.0));
                let wall = Stroke::new(3.0, ink.color);
                p.line_segment([pos2(rect.left() + 4.0, c.y), pos2(c.x - half, c.y)], wall);
                p.line_segment([pos2(c.x + half, c.y), pos2(rect.right() - 4.0, c.y)], wall);
                let (dx, sy) = (if hand { -1.0 } else { 1.0 }, if facing { 1.0 } else { -1.0 });
                let hinge = pos2(c.x - dx * half, c.y);
                let radius = 2.0 * half;
                p.line_segment([hinge, hinge + vec2(0.0, sy * radius)], ink);
                let arc = (0..=8).map(|k| {
                    let a = k as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
                    hinge + vec2(dx * radius * a.cos(), sy * radius * a.sin())
                });
                p.add(Shape::line(arc.collect(), Stroke::new(1.0, ink.color)));
                if r.on_hover_text(t(label)).clicked() {
                    pick = Some((hand, facing));
                }
            }
        });
        if let Some((hand, facing)) = pick {
            self.run("flip", json!({"ids": ids, "hand": hand, "facing": facing}));
        }
    }

    /// The slope of the floors the palette shows: a short section of the slab at its angle from its slope arrow's tail, the
    /// angle written on it, and steps that set it through `modify`, as the Slope field does; one that falls keeps falling. A
    /// floor with no slope arrow is flat until one is drawn, which the Slope Arrow tool does.
    pub(super) fn floor_slope(&mut self, ui: &mut Ui, model: &Model) {
        let ids = self.palette_ids();
        let floor = |id: &Id| match model.elements.get(id) {
            Some(Element::Floor(f)) => Some((f.slope, f.arrow.is_some())),
            _ => None,
        };
        let Some(floors) = ids.iter().map(floor).collect::<Option<Vec<_>>>().filter(|f| !f.is_empty()) else { return };
        ui.label(RichText::new(t("Slope")).strong());
        if !floors.iter().all(|(_, arrow)| *arrow) {
            ui.label(
                RichText::new(t("Flat: it has no slope arrow. Draw one from where its top stays toward where it rises."))
                    .color(pal().muted),
            );
            if self.selected_floor().is_some() && ui.button(t("Draw a slope arrow")).clicked() {
                self.set_tool(Tool::SlopeArrow(None));
            }
            return;
        }
        let slope = floors[0].0;
        let shared = floors.iter().all(|(s, _)| *s == slope);
        if shared {
            let said = format!("{}° ({}%)", text(&json!(slope)), text(&json!(slope.to_radians().tan() * 100.0)));
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, tf("Floor slope: {}", &[&said])));
            // The slab's top from the arrow's tail, rising (or falling) at its angle, as long as the picture holds; its
            // thickness square to it.
            let (thick, room) = (8.0, rect.shrink(8.0));
            let a = slope.to_radians() as f32;
            let fits = (room.height() - thick) / a.sin().abs().max(1e-6);
            let tail = if a >= 0.0 { pos2(room.left(), room.bottom() - thick) } else { room.left_top() };
            let (along, across) = (vec2(a.cos(), -a.sin()), vec2(a.sin(), a.cos()) * thick);
            let head = tail + along * room.width().min(fits);
            let p = ui.painter();
            p.extend(Shape::dashed_line(&[tail, pos2(room.right(), tail.y)], Stroke::new(1.0, pal().muted), 4.0, 3.0));
            let slab = vec![tail, head, head + across, tail + across];
            p.add(Shape::convex_polygon(slab, pal().control, Stroke::new(1.0, pal().icon)));
            p.text(rect.right_top() + vec2(-4.0, 4.0), Align2::RIGHT_TOP, said, FontId::proportional(12.0), pal().text);
        }
        let sign = if slope < 0.0 { -1.0 } else { 1.0 };
        let mut pick = None;
        ui.horizontal(|ui| {
            for (label, percent) in [(msg!("Flat"), 0.0), ("1%", 1.0), ("2%", 2.0), ("5%", 5.0)] {
                let degrees = sign * f64::atan(percent / 100.0).to_degrees();
                if ui.selectable_label(shared && (slope - degrees).abs() < 1e-9, t(label)).clicked() {
                    pick = Some(degrees);
                }
            }
        });
        if let Some(degrees) = pick {
            self.run("modify", json!({"ids": ids, "slope": degrees}));
        }
    }

    /// Profile endpoints in their own plane: numeric changes move joined ends just as the grips do.
    pub(super) fn roof_profile_coordinates(&mut self, ui: &mut Ui) {
        use bimcraft_core::geom::P2;
        if !self.editing_roof_profile() {
            return;
        }
        ui.label(t("Along the reference line; height above the roof base."));
        let Some(sk) = &self.sketch else { return };
        let picked: Vec<_> = sk.picked.iter().copied().collect();
        let &[i] = picked.as_slice() else {
            ui.label(t("Select a profile line to edit its end coordinates."));
            return;
        };
        let Some(line) = sk.lines.get(i) else { return };
        let ends = [line.start(), line.end()];
        let units = self.session.model.units;
        let mut change = None;
        grid(ui, ("roof-profile", i), |ui| {
            for (end, along, label, key) in [
                (0, true, msg!("Start Along"), "profile-start-along"),
                (0, false, msg!("Start Height"), "profile-start-height"),
                (1, true, msg!("End Along"), "profile-end-along"),
                (1, false, msg!("End Height"), "profile-end-height"),
            ] {
                let name = ui.label(t(label));
                let p = ends[end];
                if let Some(typed) = self.field(ui, 1 + i as Id, key, units.length(if along { p.0 } else { p.1 }), name.id, "") {
                    change = Some((p, along, typed));
                }
                ui.end_row();
            }
        });
        if let Some((from, along, typed)) = change {
            match units.parse(&typed) {
                Some(value) => {
                    if let Some(sk) = &mut self.sketch {
                        sk.move_end(from, if along { P2(value, from.1) } else { P2(from.0, value) });
                    }
                    self.status = Status::default();
                }
                None => self.status = Status { text: t("Enter a length in the project's units.").into(), error: true },
            }
        }
    }

    /// A roof's sketch (a new roof's footprint or Edit Boundary's) with lines picked: their Slope, the angle in degrees the roof's
    /// edges along them rise at, blank for the roof's own. Several picked lines show mixed values honestly and change together, and
    /// Finish Edit Mode sends it with the lines for the core to give the edges along the line theirs (`slopes`).
    pub(super) fn sketch_slope(&mut self, ui: &mut Ui) {
        let Some(sk) = &self.sketch else { return };
        let roof = match sk.of {
            crate::sketch::Of::Contour(draft) => matches!(draft.target, crate::contour::ContourTarget::Roof { .. }),
            crate::sketch::Of::Edit(id) => matches!(self.session.model.elements.get(id), Some(Element::Roof(_))),
            _ => false,
        };
        let picked: Vec<usize> = sk.picked.iter().copied().collect();
        let (true, Some(&i)) = (roof, picked.first()) else { return };
        let lines: Vec<_> = picked.iter().filter_map(|i| sk.lines.get(*i)).collect();
        let Some(line) = lines.first() else { return };
        let slope = line.slope.unwrap_or(0.0);
        let mixed_pitch = lines.iter().any(|l| l.slope.unwrap_or(0.0) != slope);
        let current = if mixed_pitch {
            t("Varies").to_string()
        } else if slope > 0.0 {
            roof_pitch_text(slope)
        } else {
            String::new()
        };
        let mut defines = line.defines_slope.unwrap_or(true);
        let mixed = lines.iter().any(|l| l.defines_slope.unwrap_or(true) != defines);
        if mixed {
            defines = false;
        }
        if ui.add(egui::Checkbox::new(&mut defines, t("Defines Slope")).indeterminate(mixed)).changed()
            && let Some(sk) = &mut self.sketch
        {
            for &i in &picked {
                if let Some(line) = sk.lines.get_mut(i) {
                    line.defines_slope = Some(defines);
                }
            }
        }
        if !defines && !mixed {
            return;
        }
        let mut typed = None;
        grid(ui, ("sketch-slope", &picked), |ui| {
            let name = ui.label(t("Slope"));
            typed = self.field(ui, 1 + i as Id, "sketch-slope", current, name.id, t("Degrees or pitch (6:12, 6/12 or 50%)"));
            ui.end_row();
        });
        let Some(typed) = typed else { return };
        let max = bimcraft_core::model::MAX_SLOPE;
        match if typed.trim().is_empty() { Some(0.0) } else { roof_pitch(&typed) } {
            Some(slope) => {
                if let Some(sk) = &mut self.sketch {
                    for &i in &picked {
                        if let Some(l) = sk.lines.get_mut(i) {
                            l.slope = Some(slope);
                        }
                    }
                }
            }
            None => {
                self.status = Status {
                    text: tf("Degrees from 0 to {}, or positive pitch (6:12, 6/12 or 50%). Blank inherits.", &[&max.to_string()]),
                    error: true,
                };
            }
        }
    }

    /// A boundary line that Pick Walls placed, picked alone in Modify: the wall it came from, whether it follows the
    /// wall's core or its finish, and its offset. A change puts the line back on the face and is one step of the sketch's
    /// undo, as a grip moved is.
    pub(super) fn sketch_pick(&mut self, ui: &mut Ui) {
        let Some(sk) = &self.sketch else { return };
        if !matches!(self.tool, Tool::Modify) {
            return;
        }
        let picked: Vec<usize> = sk.picked.iter().copied().collect();
        let [i] = picked[..] else { return };
        let Some(p) = sk.picks.get(&i).copied() else { return };
        let m = Arc::clone(&self.session.model);
        let Some(w) = m.wall(p.wall) else { return };
        let mut core = p.face.is_core();
        let mut typed = None;
        grid(ui, ("sketch-pick", i), |ui| {
            let name = ui.label(t("Wall"));
            let _ = name;
            ui.label(format!("{} ({})", w.type_name, p.wall));
            ui.end_row();
            ui.checkbox(&mut core, t("Extend into wall (to core)"));
            ui.end_row();
            let name = ui.label(t("Offset:"));
            typed = self.field(ui, 3 + i as Id, "sketch-pick-offset", m.length(p.offset), name.id, m.units.name());
            ui.end_row();
        });
        let face_changed = core != p.face.is_core();
        if face_changed && core && bimcraft_core::walls::core_faces(&m, w).is_none() {
            self.status = Status { text: msg!("This wall has no core: its faces are its finish faces.").into(), error: true };
            return;
        }
        let offset = match typed {
            Some(text) if text.trim().is_empty() => Some(0.0),
            Some(text) => m.units.parse(&text),
            None => Some(p.offset),
        };
        let Some(offset) = offset else {
            self.status = Status { text: tf("Offset: a number in {}", &[m.units.name()]), error: true };
            return;
        };
        if !face_changed && (offset - p.offset).abs() <= f64::EPSILON {
            return;
        }
        if let Some(sk) = &mut self.sketch
            && let Some(p) = sk.picks.get_mut(&i)
        {
            if face_changed {
                p.face = p.face.with_core(core);
            }
            p.offset = offset;
        }
        self.refit_picks();
    }

    /// The Type Selector: the category and the type of what the palette shows, a drop-down of
    /// the category's types.
    pub(super) fn type_selector(&mut self, ui: &mut Ui, model: &Model, subject: Subject) {
        let (category, mut current) = match subject {
            Subject::Element(id) => match model.elements.get(id) {
                Some(e) => (e.category(), self.elements_json(model, &[id]).first().and_then(|j| j["type"].as_str().map(String::from))),
                None => return,
            },
            Subject::Elements(category) => (category, self.shared_type(model)),
            Subject::Mixed(_) => ("multiple categories", None),
            Subject::New(category) => {
                (category, self.types.get(category).cloned().or_else(|| model.default_type(category).map(String::from)))
            }
            Subject::Plan(_) => ("floor plan", None),
            Subject::CeilingPlan => ("ceiling plan", None),
            Subject::View3D => ("3d view", None),
            Subject::Schedule => ("schedule", None),
        };
        // A region being sketched has the type its sketch will make; one selected has its own.
        if matches!(subject, Subject::New("region"))
            && let Some(sk) = &self.sketch
        {
            current = Some(sk.region.0.clone());
        }
        // A component's: its family over its type; every family's types to pick from. A door's or a window's: the project's own
        // types, then those of its families, each as `Family: Type`.
        let hosted = match category {
            "door" => Some(bimcraft_core::family::Category::Door),
            "window" => Some(bimcraft_core::family::Category::Window),
            _ => None,
        };
        let pairs: Vec<(String, String)> = model
            .families
            .iter()
            .filter(|(_, x)| match (category, &self.tool) {
                ("component", Tool::Fixture(key)) => crate::mep::kinds(key).contains(&x.category),
                ("component", _) => !x.category.hosted(),
                _ => hosted == Some(x.category),
            })
            .flat_map(|(f, x)| x.types.keys().map(move |t| (f.clone(), t.clone())))
            .collect();
        let label = |(f, t): &(String, String)| format!("{f}: {t}");
        let picked_pair =
            if category == "component" { self.component_type() } else { hosted.and_then(|_| self.opening_pair(model, subject, category)) };
        let current = match &picked_pair {
            Some(pair) => Some(label(pair)),
            None if category == "component" => None,
            None => current,
        };
        let names: Vec<String> = if category == "component" {
            pairs.iter().map(label).collect()
        } else {
            model.type_names(category).into_iter().map(String::from).chain(pairs.iter().map(label)).collect()
        };
        // A floor or a ceiling that follows a room is of the type the room's type names.
        let followed = matches!(subject, Subject::Element(_) | Subject::Elements(_)) && self.follows_a_room(&self.palette_ids());
        let enabled = !names.is_empty() && !followed;
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), if enabled { Sense::click() } else { Sense::hover() });
        r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, enabled, t("Type Selector")));
        let p = ui.painter();
        p.rect(
            rect,
            3.0,
            pal().surface,
            Stroke::new(1.0, if r.hovered() && enabled { pal().hover } else { pal().border }),
            StrokeKind::Inside,
        );
        let swatch = Rect::from_min_size(rect.min + vec2(5.0, 5.0), vec2(40.0, 40.0));
        p.rect_filled(swatch, 2.0, pal().bar);
        icons::paint(p, icon(category), swatch.shrink(8.0), pal().icon);
        let x = swatch.right() + 10.0;
        let family = match subject {
            Subject::Plan(_) => t("Floor Plan").to_string(),
            Subject::CeilingPlan => t("Ceiling Plan").to_string(),
            Subject::View3D => t("3D View").to_string(),
            Subject::Mixed(_) => t("Multiple Categories").to_string(),
            _ => lang::category(category, false),
        };
        let (family, below) = match &picked_pair {
            Some((f, t)) => (f.clone(), Some(t.clone())),
            None => (family, current.clone()),
        };
        let first = if below.is_some() { rect.top() + 16.0 } else { rect.center().y };
        p.text(egui::pos2(x, first), Align2::LEFT_CENTER, family, FontId::proportional(13.0), pal().text);
        if let Some(t) = &below {
            p.text(egui::pos2(x, rect.top() + 34.0), Align2::LEFT_CENTER, t, FontId::proportional(12.5), pal().muted);
        }
        if enabled {
            let c = egui::pos2(rect.right() - 14.0, rect.center().y);
            p.add(Shape::convex_polygon(vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)], pal().icon, Stroke::NONE));
        }
        if r.has_focus() {
            p.rect_stroke(rect, 3.0, crate::style::focus_ring(), StrokeKind::Inside);
        }
        let mut picked = None;
        // A component's list holds every family's types, more than a window has room for (issue 64): it scrolls, as tall as
        // the room on the selector's roomier side.
        let window = ui.ctx().content_rect();
        let room = (window.bottom() - rect.bottom()).max(rect.top() - window.top()) - 16.0;
        // As wide as the selector, frame and all: what the list's width sets is the inside of its frame, and a long name is cut
        // short rather than widen it.
        let margin = ui.style().spacing.menu_margin.sum().x;
        let inside = rect.width() - margin;
        Popup::menu(&r).width(inside).show(|ui| {
            ui.set_max_width(inside);
            let walls = category == "wall";
            let sections = if walls { type_sections(&names, |n| curtain_type(model, n)) } else { vec![(None, names.clone())] };
            egui::ScrollArea::vertical().max_height(room.max(100.0)).auto_shrink([false, true]).show(ui, |ui| {
                for (heading, names) in &sections {
                    if let Some(h) = heading {
                        ui.label(RichText::new(t(h)).small().strong().color(pal().muted));
                    }
                    for n in names {
                        ui.horizontal(|ui| {
                            let mut clicked = false;
                            if walls {
                                let (swatch, sample) = ui.allocate_exact_size(LAYERS, Sense::click());
                                wall_type_sample(ui, swatch, model, n);
                                clicked |= sample.clicked();
                            }
                            let row = egui::Button::selectable(current.as_ref() == Some(n), (n.as_str(), egui::Atom::grow())).truncate();
                            let wide = ui.available_width();
                            clicked |= ui.add_sized(vec2(wide, 22.0), row).on_hover_text(n.as_str()).clicked();
                            if clicked {
                                picked = Some(n.clone());
                            }
                        });
                    }
                }
            });
        });
        let pair = picked.as_ref().and_then(|n| pairs.iter().find(|p| label(p) == *n)).cloned();
        match (picked, subject) {
            (Some(n), Subject::Element(_) | Subject::Elements(_)) if current.as_ref() != Some(&n) && pair.is_some() => {
                if let Some((f, t)) = pair {
                    self.run("modify", json!({"ids": self.palette_ids(), "family": f, "type": t}));
                }
            }
            (Some(_), Subject::New("component")) => self.component = pair,
            (Some(_), Subject::New(category @ ("door" | "window"))) if pair.is_some() => {
                if let Some((f, t)) = pair {
                    self.opening_families.insert(category, f);
                    self.types.insert(category, t);
                }
            }
            (Some(n), Subject::Element(_) | Subject::Elements(_)) if current.as_ref() != Some(&n) => {
                // One of the project's own types takes a door or window off the family it was of.
                let mut p = json!({"ids": self.palette_ids(), "type": n});
                if hosted.is_some() {
                    p["family"] = Value::Null;
                }
                self.modify_type(p);
            }
            (Some(n), Subject::New("region")) => {
                if let Some(sk) = &mut self.sketch {
                    sk.region.0 = n.clone();
                }
                self.types.insert("region", n);
            }
            (Some(n), Subject::New(category)) => {
                self.opening_families.remove(category);
                self.types.insert(category, n);
            }
            _ => {}
        }
    }

    /// The element's parameters, group by group.
    /// The elements' parameters, group by group: what they share shows, what varies is blank.
    /// An edit changes all of them, in one step.
    pub(super) fn parameters(&mut self, ui: &mut Ui, model: &Model, ids: &[Id], rows: &[Row]) {
        let Some(&id) = ids.first() else { return };
        let all = self.elements_json(model, ids);
        let Some(first) = all.first().map(Arc::clone) else { return };
        let v: serde_json::Map<String, Value> = rows
            .iter()
            .map(|r| (r.1, r.3))
            .chain([("top_level", Shown), ("enclosed", Shown), ("host", Shown)])
            .map(|(k, kind)| {
                let one = field_of(&first, k, kind);
                let shared = all.iter().all(|e| field_of(e, k, kind) == one);
                (k.to_string(), if shared { one } else { Value::Null })
            })
            .collect();
        let v = Value::Object(v);
        let levels: Vec<String> = model.levels().iter().map(|(_, l)| l.name.clone()).collect();
        // What an element points at is in its JSON as a GUID, or as an id for the one beside it.
        let id_of = |v: &Value| v.as_u64().or_else(|| v.as_str().and_then(Guid::parse).and_then(|g| model.elements.id(g)));
        let level_name = |v: &Value| id_of(v).and_then(|l| model.level(l)).map_or_else(String::new, |l| l.name.clone());
        // Components all of work plane-based families show where they are on their work planes.
        let based = ids.iter().all(|id| match model.elements.get(*id) {
            Some(Element::Component(c)) => model.families.get(&c.family).is_some_and(|f| f.work_plane_based),
            _ => false,
        });
        let mut groups: Vec<&'static str> = Vec::new();
        for (g, ..) in rows {
            if !groups.contains(g) {
                groups.push(g);
            }
        }
        let mut change: Option<(&str, Result<Value, String>)> = None;
        // A second field the change sets with it: a room's Limit Offset, kept where its top is as its Upper Limit changes.
        let mut also: Option<(&str, Value)> = None;
        let mut crop = None;
        let mut range = false;
        // An element a link was clicked for: the selection.
        let mut select = None;
        // A stair's sign clicked: the rules it is outside of, in a window of their own.
        let mut findings = false;
        // A framing type whose Type Properties were asked for.
        let mut edit_framing = None;
        // A starter framing type the project lacks, picked: `frame` makes it and frames the selection with it.
        let mut frame_with: Option<String> = None;
        let units = model.units;
        let f = Format::of(model, self.show_units);
        // A note on a sheet sits in paper mm.
        let paper = matches!(model.elements.get(id), Some(Element::Text(n)) if model.sheet(n.view).is_some());
        // A floor or a ceiling that follows a room: its level and offset are the room's, shown and not typed.
        let followed = self.follows_a_room(ids);
        for group in groups {
            let open = !self.collapsed.contains(group);
            if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
                self.collapsed.insert(group);
            }
            if !open {
                continue;
            }
            grid(ui, ("properties", id, group), |ui| {
                for &(_, key, label, kind) in rows.iter().filter(|r| r.0 == group) {
                    if !work_plane_row(label, based) {
                        continue;
                    }
                    let val = &v[key];
                    // A length one element hasn't got (a straight wall's radius): no row.
                    if ids.len() == 1 && matches!(kind, LengthShown | LengthIf) && val.is_null() {
                        continue;
                    }
                    // An image has a page, a paper and a scale when it is a PDF's page, and no row of them else; nor does it snap
                    // to its lines when it has none to snap to.
                    let flag = key == "front" || (key == "snaps" && !first["paper"].is_null());
                    if ids.len() == 1 && first["category"] == "image" && val.is_null() && !flag {
                        continue;
                    }
                    if ids.len() == 1 && !relevant(&first, key) {
                        continue;
                    }
                    let kind = match kind {
                        Height if !v["top_level"].is_null() => LengthShown,
                        Length if key == "offset" && !v["host"].is_null() => LengthShown,
                        Point if paper => PaperPoint,
                        Length if followed && key == "offset" => LengthShown,
                        kind => kind,
                    };
                    let label = t(label);
                    let name = ui.label(label);
                    // A row whose name doesn't say all it does: what it means, on hover.
                    let name = match model.elements.get(id) {
                        Some(Element::ModelGroup(_)) if key == "flexible" => name.on_hover_text(t(crate::groups::FLEXIBLE_TIP)),
                        _ => name,
                    };
                    match kind {
                        // A component's Work Plane, `Level : Level 1`: what it is on in the interface's words, its name as it is.
                        Shown if key == "work_plane" => {
                            let said = text(val);
                            let said = said.split_once(" : ").map_or(said.clone(), |(what, name)| format!("{} : {name}", t(what)));
                            ui.label(RichText::new(said).color(pal().muted));
                        }
                        // A stair outside its building code: how many rules, and a click lists them.
                        Shown
                            if key == "code_check"
                                && ids.len() == 1
                                && first["code_findings"].as_array().is_some_and(|f| !f.is_empty()) =>
                        {
                            let n = first["code_findings"].as_array().map_or(0, Vec::len);
                            let said = if n == 1 { t("Outside 1 rule").to_string() } else { tf("Outside {} rules", &[&n.to_string()]) };
                            let r = ui
                                .add(Button::new(RichText::new(said).color(crate::codes::OUTSIDE)).small())
                                .on_hover_text(t("Click to see which rules, and what would bring it inside them"));
                            if r.clicked() {
                                findings = true;
                            }
                        }
                        Shown => {
                            let said = text(val);
                            ui.label(RichText::new(t(&said)).color(pal().muted));
                        }
                        // An angle's degrees; else lengths.
                        Values if v["kind"] == "angular" => {
                            ui.label(RichText::new(shown(Angle, val, &f)).color(pal().muted));
                        }
                        LengthShown | AreaShown | Mm2Shown | VolumeShown | Mm3Shown | Weight | Ratio | MetresShown | Values => {
                            ui.label(RichText::new(shown(kind, val, &f)).color(pal().muted));
                        }
                        LevelName => {
                            ui.label(RichText::new(level_name(val)).color(pal().muted));
                        }
                        ViewName => {
                            let name = id_of(val).and_then(|v| model.view_name(v)).unwrap_or_default();
                            ui.label(RichText::new(name).color(pal().muted));
                        }
                        Range => {
                            // One plan's from its levels by name; plans picked together, each from its own level.
                            let r = wide_button(ui, t("Edit…"));
                            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tf("Edit {}", &[label])));
                            range |= r.clicked();
                        }
                        Crop => {
                            let mut on = !val.is_null();
                            let r = ui.checkbox(&mut on, "");
                            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
                            if r.labelled_by(name.id).changed() {
                                crop = Some(on);
                            }
                        }
                        Flag => {
                            let mut on = val.as_bool().unwrap_or(false);
                            let r = ui.checkbox(&mut on, "");
                            // A checkbox without text names itself "" for screen readers: give it its row's name.
                            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
                            if r.labelled_by(name.id).changed() {
                                change = Some((key, Ok(json!(on))));
                            }
                        }
                        Level if followed && key == "level" => {
                            ui.label(RichText::new(level_name(val)).color(pal().muted));
                        }
                        Level => {
                            if let Some(l) = combo(ui, (id, key), name.id, &level_name(val), &levels) {
                                change = Some((key, Ok(json!(l))));
                            }
                        }
                        UpperLimit => {
                            let none = t("Not Bounded");
                            let options: Vec<String> = std::iter::once(none.to_string()).chain(levels.iter().cloned()).collect();
                            let now = if val.is_null() { none.to_string() } else { level_name(val) };
                            if let Some(l) = combo(ui, (id, key), name.id, &now, &options) {
                                let upper = levels.iter().position(|n| *n == l).and_then(|i| model.levels().get(i).map(|(lid, _)| *lid));
                                // One room: its top stays where it is, its Limit Offset now measured from the new limit.
                                if let ([_], Some(Element::Room(r))) = (ids, model.elements.get(id)) {
                                    let (_, top) = model.room_span(r);
                                    let from = upper.map_or_else(|| model.elevation(r.level), |u| model.elevation(u));
                                    also = Some(("limit_offset", json!(top - from)));
                                }
                                change = Some((key, Ok(if l == none { Value::Null } else { json!(l) })));
                            }
                        }
                        TopLevel => {
                            let none = t("Unconnected");
                            let options: Vec<String> = std::iter::once(none.to_string()).chain(levels.iter().cloned()).collect();
                            let current = if val.is_null() { none.to_string() } else { level_name(val) };
                            if let Some(l) = combo(ui, (id, key), name.id, &current, &options) {
                                change = Some((key, Ok(if l == none { Value::Null } else { json!(l) })));
                            }
                        }
                        // Shown by its label; a centre line by default, which the wall's JSON leaves out.
                        LocationLine => {
                            let now = val.as_str().and_then(Location::from_name).unwrap_or_default();
                            let options: Vec<String> = Location::ALL.iter().map(|l| t(l.label()).to_string()).collect();
                            if let Some(l) = combo(ui, (id, key), name.id, t(now.label()), &options)
                                && let Some(loc) = Location::ALL.iter().find(|loc| t(loc.label()) == l)
                            {
                                change = Some((key, Ok(json!(loc.name()))));
                            }
                        }
                        LineStyle => {
                            let options: Vec<String> = model.line_styles.keys().cloned().collect();
                            if let Some(s) = style_combo(ui, (id, key), name.id, val.as_str().unwrap_or_default(), &options, model) {
                                change = Some((key, Ok(json!(s))));
                            }
                        }
                        // Invisible lines first, then the styles; picked, none is null.
                        RegionLines => {
                            let invisible = t("<Invisible lines>").to_string();
                            let options: Vec<String> =
                                std::iter::once(invisible.clone()).chain(model.line_styles.keys().cloned()).collect();
                            let now = val.as_str().map_or(invisible.clone(), str::to_string);
                            if let Some(s) = style_combo(ui, (id, key), name.id, &now, &options, model) {
                                change = Some((key, Ok(if s == invisible { Value::Null } else { json!(s) })));
                            }
                        }
                        Justification => {
                            let names = [("top", "Top"), ("centre", "Centre"), ("bottom", "Bottom")];
                            let now = names.iter().find(|(k, _)| val.as_str() == Some(k)).map_or("Centre", |(_, n)| n);
                            let options: Vec<String> = names.iter().map(|(_, n)| t(n).to_string()).collect();
                            if let Some(j) = combo(ui, (id, key), name.id, t(now), &options)
                                && let Some((k, _)) = names.iter().find(|(_, n)| t(n) == j)
                            {
                                change = Some((key, Ok(json!(k))));
                            }
                        }
                        Choice(names) => {
                            let now = names.iter().find(|(k, _)| val.as_str() == Some(k)).or(names.first()).map_or("", |(_, n)| n);
                            let options: Vec<String> = names.iter().map(|(_, n)| t(n).to_string()).collect();
                            if let Some(j) = combo(ui, (id, key), name.id, t(now), &options)
                                && let Some((k, _)) = names.iter().find(|(_, n)| t(n) == j)
                            {
                                change = Some((key, Ok(json!(k))));
                            }
                        }
                        // A floor's or a roof's framing (a wall's is its type's, in Type Properties).
                        Framing => {
                            let none = t("None").to_string();
                            // The project's framing types, and the starter ones an older project lacks, which picking makes.
                            let missing = bimcraft_core::framing::PRESETS.into_iter().filter(|n| !model.types.framing.contains_key(*n));
                            let options: Vec<String> = std::iter::once(none.clone())
                                .chain(model.types.framing.keys().cloned())
                                .chain(missing.map(String::from))
                                .collect();
                            let framed = val.as_str().filter(|n| model.types.framing.contains_key(*n));
                            let now = framed.map_or(none.clone(), str::to_string);
                            ui.horizontal(|ui| {
                                let tall = ui.spacing().interact_size.y;
                                let wide = (ui.available_width() - tall - ui.spacing().item_spacing.x).max(40.0);
                                let picked = ui.allocate_ui(vec2(wide, tall), |ui| combo(ui, (id, key), name.id, &now, &options)).inner;
                                if let Some(n) = picked {
                                    if n != none && !model.types.framing.contains_key(&n) {
                                        frame_with = Some(n);
                                    } else {
                                        change = Some((key, Ok(if n == none { Value::Null } else { json!(n) })));
                                    }
                                }
                                let edit = t("Edit Framing Type");
                                let r = ui.add_enabled(framed.is_some(), Button::new("…").min_size(vec2(tall, tall)));
                                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, framed.is_some(), edit));
                                if r.on_hover_text(edit).clicked() {
                                    edit_framing = framed.map(str::to_string);
                                }
                            });
                        }
                        // Revit's greyed checkbox: Attach Top/Base and Detach Top/Base change it. Beside it, what it's attached to.
                        Attached => {
                            ui.horizontal(|ui| {
                                let mut on = !val.is_null();
                                let r = ui.add_enabled(false, Checkbox::new(&mut on, ""));
                                r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, false, on, label));
                                r.labelled_by(name.id);
                                if let Some(other) = id_of(val)
                                    && link(ui, model, other)
                                {
                                    select = Some(other);
                                }
                            });
                        }
                        Link => {
                            if let Some(other) = id_of(val)
                                && link(ui, model, other)
                            {
                                select = Some(other);
                            }
                        }
                        RoofPitch => {
                            let pitches: Vec<_> = ids
                                .iter()
                                .filter_map(|id| match model.elements.get(*id) {
                                    Some(Element::Roof(r)) => model.roof_pitch_summary(r).ok(),
                                    _ => None,
                                })
                                .collect();
                            let common = pitches
                                .first()
                                .and_then(|p| p.common)
                                .filter(|p| pitches.iter().all(|s| s.common.is_some_and(|s| (s - *p).abs() < 1e-9)));
                            let current = if pitches.len() == ids.len() {
                                common.map_or_else(|| t("Varies").to_string(), roof_pitch_text)
                            } else {
                                shown(kind, val, &f)
                            };
                            if let Some(typed) = self.field(ui, id, key, current, name.id, t("Degrees or pitch (6:12, 6/12 or 50%)")) {
                                change = Some((key, parse(kind, &typed, units)));
                            }
                        }
                        PaperSize => {
                            let current = text(val);
                            let mixed = val.is_null();
                            let named = named_paper(&current);
                            let custom = self.sheet_custom == Some(id) || (!mixed && named.is_none());
                            let (mut width, mut height) = paper_mm(&current).map_or((MIN_PAPER, MIN_PAPER), |p| (p.0, p.1));
                            let custom_label = t("Custom…").to_string();
                            let shown = if mixed {
                                String::new()
                            } else if custom {
                                tf("Custom ({} × {} mm)", &[&text(&json!(width)), &text(&json!(height))])
                            } else {
                                named.unwrap_or("").to_string()
                            };
                            let options: Vec<String> =
                                PAPER_SIZES.iter().map(|s| s.to_string()).chain(std::iter::once(custom_label.clone())).collect();
                            let mut picked = None;
                            let mut typed = None;
                            ui.vertical(|ui| {
                                picked = combo(ui, (id, key), name.id, &shown, &options);
                                if custom {
                                    let mut changed = false;
                                    ui.horizontal(|ui| {
                                        let label = ui.label(t("Width"));
                                        if let Some(text) = self.field(ui, id, "sheet-width", text(&json!(width)), label.id, "") {
                                            match number(&text.replace(',', ".")) {
                                                Some(n) if (MIN_PAPER..=MAX_PAPER).contains(&n) => {
                                                    width = n;
                                                    changed = true;
                                                }
                                                _ => {
                                                    self.status = Status {
                                                        text: tf("Size is {} to {} mm", &[&MIN_PAPER.to_string(), &MAX_PAPER.to_string()]),
                                                        error: true,
                                                    }
                                                }
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        let label = ui.label(t("Height"));
                                        if let Some(text) = self.field(ui, id, "sheet-height", text(&json!(height)), label.id, "") {
                                            match number(&text.replace(',', ".")) {
                                                Some(n) if (MIN_PAPER..=MAX_PAPER).contains(&n) => {
                                                    height = n;
                                                    changed = true;
                                                }
                                                _ => {
                                                    self.status = Status {
                                                        text: tf("Size is {} to {} mm", &[&MIN_PAPER.to_string(), &MAX_PAPER.to_string()]),
                                                        error: true,
                                                    }
                                                }
                                            }
                                        }
                                    });
                                    if changed {
                                        typed = Some(format!("{width} x {height}"));
                                    }
                                }
                            });
                            if let Some(picked) = picked {
                                if picked == custom_label {
                                    self.sheet_custom = Some(id);
                                } else {
                                    self.sheet_custom = None;
                                    change = Some((key, Ok(json!(picked))));
                                }
                            }
                            if let Some(size) = typed {
                                change = Some((key, Ok(json!(size))));
                            }
                        }
                        PaperOrientation => {
                            let names = [("landscape", "Landscape"), ("portrait", "Portrait")];
                            let now = names.iter().find(|(k, _)| val.as_str() == Some(*k)).map_or(t("Landscape"), |(_, n)| t(n));
                            let options: Vec<String> = names.iter().map(|(_, n)| t(n).to_string()).collect();
                            ui.vertical(|ui| {
                                if let Some(picked) = combo(ui, (id, key), name.id, now, &options)
                                    && let Some((k, _)) = names.iter().find(|(_, n)| t(n) == picked)
                                {
                                    change = Some((key, Ok(json!(k))));
                                }
                                if let Some(paper) = model.sheet(id).and_then(|s| s.paper()) {
                                    let size = format!("{} × {} mm", text(&json!(paper.0)), text(&json!(paper.1)));
                                    ui.label(RichText::new(size).color(pal().muted));
                                }
                            });
                        }
                        Text | Number | Angle | Slope | Length | LengthIf | Point | PaperPoint | Outline | Height | Limit(_)
                        | NumberOr(_) => {
                            // Blank across a selection may be values that differ, not nothing.
                            let hint = match kind {
                                Limit(hint) | NumberOr(hint) if ids.len() == 1 => t(hint),
                                _ => "",
                            };
                            if let Some(typed) = self.field(ui, id, key, shown(kind, val, &f), name.id, hint) {
                                let value = if kind == Slope { parse_slope(&typed, &f) } else { parse(kind, &typed, units) };
                                change = Some((key, value));
                            }
                        }
                    }
                    ui.end_row();
                }
            });
        }
        if ids.len() == 1 && v["enclosed"] == json!(false) {
            ui.label(RichText::new(t("Not enclosed: the walls around it don't close.")).color(pal().error));
        }
        if let Some(other) = select {
            self.selection = vec![other];
        }
        if range {
            self.open_view_ranges(ids);
        }
        if let Some(name) = edit_framing {
            self.type_dialog = Some(TypeDialog::new(model, "framing", name, ids.to_vec(), self.show_units));
        }
        if let Some(name) = frame_with {
            self.run("frame", json!({"ids": ids, "type": name}));
        }
        // A view's crop: on to all it shows, or off.
        if let (Some(on), &[view]) = (crop, ids) {
            self.run("crop", if on { json!({"view": view}) } else { json!({"view": view, "region": null}) });
        }
        if findings {
            self.code_findings = Some(id);
        }
        match change {
            Some((key, Ok(val))) => {
                let mut p = nested(key, val);
                if let Some((k, v)) = also {
                    p[k] = v;
                }
                p["ids"] = json!(ids);
                if key == "slope"
                    && let Some(pitch) = p["slope"].as_f64()
                    && ids.iter().any(|id| {
                        let Some(Element::Roof(r)) = model.elements.get(*id) else { return false };
                        model.roof_pitch_summary(r).is_ok_and(|s| s.individual)
                            || model.roof_with_pitch(r, pitch, false).and_then(|r| model.roof_pitch_summary(&r)).is_ok_and(|s| s.individual)
                    })
                {
                    self.roof_slope_dialog = Some(RoofSlopeDialog { before: Arc::clone(&self.session.model), params: p, all: false });
                    return;
                }
                self.run("modify", p);
            }
            Some((key, Err(e))) => self.status = Status { text: format!("{key}: {e}"), error: true },
            None => {}
        }
    }

    pub(crate) fn roof_slope_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.roof_slope_dialog.take() else { return };
        if !Arc::ptr_eq(&d.before, &self.session.model) {
            self.status = Status { text: t("The project changed; enter the roof slope again to review its effect.").into(), error: true };
            return;
        }
        let pitch = d.params["slope"].as_f64().unwrap_or(0.0);
        let mut apply = false;
        let mut cancel = false;
        let r = Modal::new(UiId::new("roof-slope-change"), t("Roof slope change")).width(520.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.label(tf("New pitch: {}°", &[&text(&json!(pitch))]));
                ui.radio_value(&mut d.all, false, t("Keep individual edge pitches"));
                ui.radio_value(&mut d.all, true, t("Apply to all defining edges"));
                ui.label(t(if pitch == 0.0 {
                    msg!("The roof becomes flat. Stored edge pitches are retained for when it is pitched again.")
                } else if d.all {
                    msg!("Every slope-defining edge uses the new pitch. Upright edges keep their settings.")
                } else {
                    msg!("Only inherited pitches change. Individual pitches keep their angles but may move vertically.")
                }));
                for id in d.params["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64) {
                    let Some(Element::Roof(old)) = d.before.elements.get(id) else { continue };
                    let Ok(next) = d.before.roof_with_pitch(old, pitch, d.all) else { continue };
                    let (before, after) = (d.before.roof_eave_height(old), d.before.roof_eave_height(&next));
                    let delta = after - before;
                    let units = d.before.units;
                    let length = |mm| if units.imperial() { units.length(mm) } else { format!("{} {}", units.length(mm), units.name()) };
                    ui.separator();
                    let effective = |r| {
                        d.before
                            .roof_pitch_summary(r)
                            .ok()
                            .and_then(|s| s.common)
                            .map_or_else(|| t("Varies").to_string(), |p| format!("{}°", text(&json!(p))))
                    };
                    ui.label(tf("Effective pitches: {} → {}", &[&effective(old), &effective(&next)]));
                    ui.label(tf("Roof {}: eave elevation {} → {}", &[&id.to_string(), &length(before), &length(after)]));
                    let note = if delta.abs() < 1e-6 {
                        t("Eave height is unchanged.").into()
                    } else {
                        tf(if delta < 0.0 { msg!("Eaves move down {}.") } else { msg!("Eaves move up {}.") }, &[&length(delta.abs())])
                    };
                    ui.label(RichText::new(note).strong());
                }
                ui.label(t("Base level and offset stay unchanged. Attached walls follow the resulting roof."));
            });
            crate::popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    apply = ui.button(t("Apply slope")).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if apply {
            d.params["roof_slope_mode"] = json!(if d.all { "all" } else { "inherited" });
            d.params["allow_eave_change"] = json!(true);
            self.run("modify", d.params);
        } else if !cancel && !r.should_close() {
            self.roof_slope_dialog = Some(d);
        }
    }
}
