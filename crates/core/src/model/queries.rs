#[allow(unused_imports)]
use super::*;

impl Model {
    /// The box round a placed scan's points in the model, mm, lowest corner first; none if `id` places no scan.
    pub fn cloud_box(&self, id: Id) -> Option<([f64; 3], [f64; 3])> {
        let Some(Element::PointCloud(pc)) = self.elements.get(id) else { return None };
        let (lo, hi) = self.clouds.get(&pc.cloud)?.bounds();
        let place = self.cloud_place(pc);
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for corner in 0..8 {
            let pick = |k: usize| (if corner >> k & 1 == 0 { lo[k] } else { hi[k] }) as f32;
            let p = place([pick(0), pick(1), pick(2)]);
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        Some((min, max))
    }

    /// Forget the layers each view and view template hides of the CAD drawings `gone`.
    pub fn forget_cad_layers(&mut self, gone: &[String]) {
        let views = self.elements.values_mut().filter_map(graphics::graphics_mut);
        for g in views.chain(self.view_templates.values_mut().map(|t| &mut t.graphics)) {
            g.layers.retain(|cad, _| !gone.contains(cad));
        }
    }

    /// The CAD drawings no import places.
    pub fn unplaced_cads(&self) -> Vec<String> {
        if self.cads.is_empty() {
            return Vec::new();
        }
        let placed: BTreeSet<&str> =
            self.elements.values().filter_map(|e| if let Element::CadImport(ci) = e { Some(ci.cad.as_str()) } else { None }).collect();
        self.cads.keys().filter(|n| !placed.contains(n.as_str())).cloned().collect()
    }

    /// The box round a placed drawing's bulk in plan, mm, south-west corner first (what lies far from the rest left out); none
    /// if `id` places no drawing.
    pub fn cad_box(&self, id: impl Key) -> Option<[P2; 2]> {
        let Some(Element::CadImport(ci)) = self.elements.get(id) else { return None };
        let [lo, hi] = self.cads.get(&ci.cad)?.bulk()?;
        let place = cad_place(ci);
        let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)].map(|p| {
            let q = place(p);
            [q, q]
        });
        crate::dxf::union(corners)
    }

    /// The next level up from `level`.
    pub fn level_above(&self, level: impl Key) -> Option<Guid> {
        let z = self.elevation(level);
        // The lowest above, the first by id of those as high: what the first above in `levels` is, without sorting them all (a
        // snap asks this at every move of the pointer, and a tower has a hundred levels).
        let above = |(id, l): (Id, &Level)| (l.elevation > z + TOL).then_some((l.elevation, id));
        let lowest = |a: &(f64, Id), b: &(f64, Id)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let found = match self.derived.made(&self.elements) {
            Some(look) => look
                .levels()
                .filter_map(|id| match self.elements.get(id) {
                    Some(Element::Level(l)) => Some((id, l)),
                    _ => None,
                })
                .filter_map(above)
                .min_by(lowest),
            None => self
                .elements
                .iter()
                .filter_map(|(&id, e)| match e {
                    Element::Level(l) => Some((id, l)),
                    _ => None,
                })
                .filter_map(above)
                .min_by(lowest),
        };
        let found = found.map(|(_, id)| self.guid(id));
        // Its twin, which tests hold it to: the first above of the levels sorted.
        #[cfg(test)]
        assert_eq!(found, self.levels().into_iter().find(|(_, l)| l.elevation > z + TOL).map(|(id, _)| self.guid(id)));
        found
    }

    pub fn thickness(&self, w: &Wall) -> f64 {
        self.types.wall.get(&w.type_name).map_or(0.0, |t| t.thickness)
    }

    /// Its base by its level and offset, whatever it's attached to: where its doors' and windows'
    /// sills are measured from.
    pub fn own_base(&self, w: &Wall) -> f64 {
        self.elevation(w.level) + w.base_offset
    }

    /// Its top by its top constraint, whatever it's attached to: its top level and its top offset above that, or its base and its
    /// height. Everything that reads a wall's top, its 3D solid, sections, IFC and what is attached to it, comes here.
    pub fn own_top(&self, w: &Wall) -> f64 {
        match w.top_level {
            Some(t) => self.elevation(t) + w.top_offset,
            None => self.own_base(w) + w.height,
        }
    }

    /// Its lowest base: on what its base is attached to, or by its level and offset.
    pub fn base_z(&self, w: &Wall) -> f64 {
        crate::walls::heights(self, w).0
    }

    /// Its highest top: under what its top is attached to, or by its top constraint.
    pub fn top_z(&self, w: &Wall) -> f64 {
        crate::walls::heights(self, w).1
    }

    /// Whether a plan of `level` cuts the wall: the wall spans the plan's cut plane.
    pub fn cut_by(&self, w: &Wall, level: impl Key) -> bool {
        self.spans(w, self.plan_range(level).cut)
    }

    /// Whether wall `w` is one a plan of `level` takes as a reference: straight, and cut by the plan. A curved wall is
    /// not one: its faces are arcs, which no reference line is (`reference_line` refuses them), so the snap takes its
    /// centre line alone (`snap`'s `wall_face_snap`).
    pub fn straight_at(&self, w: &Wall, level: impl Key) -> bool {
        w.arc == 0.0 && self.cut_by(w, level)
    }

    /// Whether a plan of `level` cuts column `e` (a structural one, a footing), as the plan draws it cut: it spans the
    /// plan's cut plane, whatever level it stands on.
    pub fn column_cut_by(&self, e: &Element, level: impl Key) -> bool {
        self.column_spans(e, self.plan_range(level).cut)
    }

    /// Whether column `e` (a structural one, a footing) spans height `z`: from its bottom, `z` or below, to its top, above.
    pub(crate) fn column_spans(&self, e: &Element, z: f64) -> bool {
        let (bottom, top) = self.column_span(e);
        bottom <= z && z < top
    }

    /// Whether the wall bounds the rooms of `level`: it spans the height rooms are found at, the level's Computation Height
    /// ([`CUT_HEIGHT`] unless set) above it, whatever the level's plan cuts at.
    pub fn bounding(&self, w: &Wall, level: impl Key) -> bool {
        let up = self.level(level).map_or(CUT_HEIGHT, |l| l.computation_height);
        self.spans(w, self.elevation(level) + up)
    }

    /// Whether the wall bounds the rooms of `level`: [`Model::bounding`], and its Room Bounding on.
    pub fn room_bounding(&self, w: &Wall, level: impl Key) -> bool {
        w.room_bounding && self.bounding(w, level)
    }

    /// The outlines of the columns (and structural columns) that bound the rooms of `level`: Room Bounding on, standing at
    /// the level's Computation Height.
    pub fn bounding_columns(&self, level: impl Key) -> Vec<Vec<P2>> {
        let level = self.guid(level);
        let z = self.elevation(level) + self.level(level).map_or(CUT_HEIGHT, |l| l.computation_height);
        // In order of id, the columns and the structural ones: from the lookup when it is made, those whose heights reach z.
        let mut ids: Vec<Id> = match self.derived.made(&self.elements) {
            Some(look) => look.columns_between(z - 1.0, z + 1.0).into_iter().collect(),
            None => {
                let mut ids = self.rare("column");
                ids.extend(self.rare("structuralcolumn"));
                ids
            }
        };
        ids.sort_unstable();
        // Its twin, which tests hold it to: every column asked.
        #[cfg(test)]
        if self.derived.made(&self.elements).is_some() {
            let found: BTreeSet<Id> = ids.iter().copied().collect();
            for (id, _) in self.elements.iter().filter(|(_, e)| e.column().is_some() && self.column_spans(e, z)) {
                assert!(found.contains(id), "a column that reaches a level's rooms isn't found by height");
            }
        }
        ids.into_iter()
            .filter_map(|id| self.elements.get(id))
            .filter(|e| matches!(e, Element::Column(c) | Element::StructuralColumn(c) if c.room_bounding && self.column_spans(e, z)))
            .map(|e| self.column_outline(e))
            .filter(|o| o.len() >= 3)
            .collect()
    }

    /// Whether the wall spans height `z`.
    pub(crate) fn spans(&self, w: &Wall, z: f64) -> bool {
        self.base_z(w) <= z && z < self.top_z(w)
    }

    /// The view range plan `key` has (a level's own plan, or a plan view): its own, unless a view template it follows controls
    /// it, or it is a dependent view, which has its parent's.
    pub fn view_range_of(&self, key: impl Key) -> ViewRange {
        // A detail view follows the plan it is a fragment of.
        let key = match self.elements.get(key) {
            Some(Element::DetailView(v)) => v.parent,
            _ => self.plan_source(key),
        };
        let (range, graphics) = match self.elements.get(key) {
            Some(Element::Level(l)) => (l.view_range, &l.graphics),
            Some(Element::PlanView(v)) => (v.view_range, &v.graphics),
            _ => return ViewRange::default(),
        };
        graphics
            .template
            .as_ref()
            .and_then(|n| self.view_templates.get(n))
            .filter(|t| t.controls.contains(&graphics::Group::Range))
            .and_then(|t| t.view_range)
            .unwrap_or(range)
    }

    /// The heights of the view range of plan `key`, each plane from the level it is measured from ([`ViewRange`]): the top
    /// never below the cut plane (the level above may be), and unlimited planes infinite.
    pub fn plan_range(&self, key: impl Key) -> PlanRange {
        let level = self.plan_level(key).map(|l| self.guid(l)).unwrap_or_default();
        let r = self.range_heights(level, &self.view_range_of(key));
        PlanRange { top: r.top.max(r.cut), ..r }
    }

    /// The default 3D view's section box, its min and max corners, if plan `key` follows it (a dependent view as its parent
    /// does) and it's on.
    pub fn plan_box(&self, key: impl Key) -> Option<([f64; 3], [f64; 3])> {
        let follows = match self.elements.get(self.plan_source(key)) {
            Some(Element::Level(l)) => l.section_box,
            Some(Element::PlanView(v)) => v.section_box,
            _ => false,
        };
        follows.then(|| self.default_3d().and_then(|v| self.section_box(v))).flatten()
    }

    /// The heights plan `key` shows: its view range's, or, following the section box, from the box's bottom up to its top,
    /// where it cuts. What a plan draws and snaps to; commands that ask what a plan cuts keep its own range.
    pub fn shown_range(&self, key: impl Key) -> PlanRange {
        match self.plan_box(key) {
            Some((lo, hi)) => PlanRange { top: hi[2], cut: hi[2], bottom: lo[2], depth: lo[2] },
            None => self.plan_range(key),
        }
    }

    /// The crop plan `key` is drawn with: its own crop region, cut to the section box's sides when it follows the box.
    pub fn shown_crop(&self, key: impl Key) -> Option<[P2; 2]> {
        let own = self.crop_of(key);
        let Some((lo, hi)) = self.plan_box(key) else { return own };
        let (blo, bhi) = (P2(lo[0], lo[1]), P2(hi[0], hi[1]));
        Some(match own {
            Some([a, b]) => [P2(a.0.max(blo.0), a.1.max(blo.1)), P2(b.0.min(bhi.0), b.1.min(bhi.1))],
            None => [blo, bhi],
        })
    }

    /// The level plan `key` is of: a level itself, or the level of a plan view.
    pub fn plan_level(&self, key: impl Key) -> Option<Id> {
        match self.elements.get(key)? {
            Element::Level(_) => self.elements.id(key),
            Element::PlanView(v) => self.elements.id(v.level),
            // A detail of a plan is of the plan's level.
            Element::DetailView(v) => self.plan_level(v.parent),
            _ => None,
        }
    }

    /// Element `id` if it is a plan view.
    pub fn plan_view(&self, id: impl Key) -> Option<&PlanView> {
        match self.elements.get(id) {
            Some(Element::PlanView(v)) => Some(v),
            _ => None,
        }
    }

    /// Plan view `view` if it is a plan view of `level`.
    pub fn plan_view_of(&self, view: impl Key, level: impl Key) -> Option<&PlanView> {
        match self.elements.get(view) {
            Some(Element::PlanView(v)) if self.same(v.level, level) => Some(v),
            _ => None,
        }
    }

    /// The plan views of `level`, in element order.
    pub fn plan_views(&self, level: impl Key) -> Vec<(Id, &PlanView)> {
        self.rare("planview")
            .into_iter()
            .filter_map(|id| match self.elements.get(id) {
                Some(Element::PlanView(v)) if self.same(v.level, level) => Some((id, v)),
                _ => None,
            })
            .collect()
    }

    /// The plan whose view range, graphics (and so scale and detail) plan `key` follows: itself, or a dependent view's parent.
    pub fn plan_source(&self, key: impl Key) -> Guid {
        match self.elements.get(key) {
            Some(Element::PlanView(PlanView { parent: Some(p), .. })) => *p,
            _ => self.guid(key),
        }
    }

    /// The crop region of plan `key`: its own, whichever kind of plan it is.
    pub fn crop_of(&self, key: impl Key) -> Option<[P2; 2]> {
        match self.elements.get(key)? {
            Element::Level(l) => l.crop,
            Element::PlanView(v) => v.crop,
            // A detail shows its fragment, whichever plan its parent is.
            Element::DetailView(v) if self.plan_level(v.parent).is_some() => Some(v.region),
            _ => None,
        }
    }

    /// The view an annotation is in: a level's own plan, a plan view, a sheet, a section, an elevation or a detail view;
    /// none for what isn't annotation.
    pub fn annotation_plan(&self, e: &Element) -> Option<Guid> {
        match e {
            Element::Dimension(d) => Some(d.view.unwrap_or(d.level)),
            Element::Tag(t) => t.view.or_else(|| self.level_of(e)),
            Element::Text(Note { view, .. })
            | Element::Annotation(Annotation { view, .. })
            | Element::Table(crate::table::Table { view, .. })
            | Element::NorthArrow(NorthArrow { view, .. })
            | Element::Spot(Spot { view, .. })
            | Element::DetailLine(DetailLine { view, .. })
            | Element::FilledRegion(FilledRegion { view, .. })
            | Element::DetailGroup(DetailGroup { view, .. })
            | Element::RepeatingDetail(RepeatingDetail { view, .. }) => Some(*view),
            _ => None,
        }
    }

    /// Whether annotation `e` is in its plan's reflected ceiling plan rather than its floor plan.
    pub fn annotation_ceiling(e: &Element) -> bool {
        match e {
            Element::Dimension(Dimension { ceiling, .. })
            | Element::Tag(Tag { ceiling, .. })
            | Element::Text(Note { ceiling, .. })
            | Element::Spot(Spot { ceiling, .. })
            | Element::DetailLine(DetailLine { ceiling, .. })
            | Element::FilledRegion(FilledRegion { ceiling, .. }) => *ceiling,
            _ => false,
        }
    }

    /// Whether plan `key` draws annotation `e`, its floor plan or, `up`, its reflected ceiling plan: when it is in that plan,
    /// or in the same plan of the parent of a dependent view. A view that is no plan (a section, a sheet) has only itself.
    pub fn annotation_in(&self, e: &Element, key: impl Key, up: bool) -> bool {
        let Some(at) = self.annotation_plan(e) else { return false };
        let key = self.guid(key);
        Self::annotation_ceiling(e) == up
            && (at == key || matches!(self.elements.get(key), Some(Element::PlanView(PlanView { parent: Some(p), .. })) if *p == at))
    }

    /// The names of a category's types (wall, floor, door or window, in any case, singular or
    /// plural); none for the others.
    pub fn type_names(&self, category: &str) -> Vec<&str> {
        fn names<T>(m: &BTreeMap<String, T>) -> Vec<&str> {
            m.keys().map(String::as_str).collect()
        }
        match crate::cmd_helpers::category(category).as_str() {
            "region" => names(&self.region_types),
            "text" => names(&self.text_types),
            "dimension" => names(&self.dimension_types),
            "spotcoordinate" => names(&self.spot_coordinate_types),
            "spot" => names(&self.spot_elevation_types),
            "level" => names(&self.level_types),
            "section" => names(&self.section_types),
            "elevation" => names(&self.elevation_types),
            "grid" => names(&self.grid_types),
            "wall" => names(&self.types.wall),
            "floor" => names(&self.types.floor),
            "door" => names(&self.types.door),
            "window" => names(&self.types.window),
            "column" => names(&self.types.column),
            "structuralcolumn" => names(&self.types.structural_column),
            "footing" => names(&self.types.footing),
            "roof" => names(&self.types.roof),
            "ceiling" => names(&self.types.ceiling),
            "railing" => names(&self.types.railing),
            "toposolid" => names(&self.types.toposolid),
            "room" => names(&self.types.room),
            "stair" => names(&self.types.stair),
            "ramp" => names(&self.types.ramp),
            "curtainpanel" => names(&self.types.curtain_panel),
            "mullion" => names(&self.types.mullion),
            "cornermullion" => names(&self.types.corner_mullion),
            "framing" => names(&self.types.framing),
            "framingsystem" => names(&self.types.framing_system),
            run if RUN_CATEGORIES.contains(&run) => self.types.runs.get(run).map(names).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The type a new element of `category` gets when none is named: the one a new model starts
    /// with, else the first by name.
    pub fn default_type(&self, category: &str) -> Option<&str> {
        let preferred = match crate::cmd_helpers::category(category).as_str() {
            "region" => return fills::default_region_type(&self.region_types, self.language).map(String::as_str),
            "text" => return crate::text::default_type(&self.text_types).map(String::as_str),
            "dimension" => return crate::dims::default_type(&self.dimension_types, DimKind::Aligned).map(String::as_str),
            "spotcoordinate" => {
                return crate::spots::default_type(&self.spot_coordinate_types, crate::coordinates::Origin::Survey).map(String::as_str);
            }
            "spot" => return crate::elevation_types::default_spot_type(&self.spot_elevation_types).map(String::as_str),
            "level" => return crate::elevation_types::default_level_type(&self.level_types).map(String::as_str),
            "section" => return crate::headings::default_section_type(&self.section_types).map(String::as_str),
            "elevation" => return crate::headings::default_elevation_type(&self.elevation_types).map(String::as_str),
            "grid" => return crate::grids::default_type(&self.grid_types, self.language).map(String::as_str),
            "wall" | "floor" => "Generic - 200mm",
            "toposolid" => "Generic - 300mm",
            "door" => "Single 900 x 2100",
            "column" => "Rectangular 400 x 400",
            "roof" => "Generic - 300mm",
            "ceiling" => "Generic - 20mm",
            "railing" => "Railing - 1000mm",
            "room" => ROOM_TYPE,
            "stair" => "Monolithic 150mm",
            "ramp" => RAMP_TYPE,
            "curtainpanel" => crate::curtain::GLAZED,
            "mullion" => crate::curtain::RECTANGULAR_MULLION,
            "cornermullion" => crate::curtain::RECTANGULAR_CORNER,
            "framing" => crate::framing::DEFAULT_TYPE,
            "structuralcolumn" => "Concrete 300 x 300",
            "footing" => "Footing 1200 x 1200",
            "beam" => "Beam 200 x 500",
            "stripfooting" => "Strip 600 x 300",
            "pipe" => "PVC 50",
            "duct" => "Rectangular 400 x 300",
            "conduit" => "PVC 25",
            "cabletray" => "Perforated 100 x 50",
            "wire" => "Wire 2.5",
            "downconductor" => "Steel 8",
            "groundconductor" => "Copper 9",
            "cable" => "Cat6",
            _ => "Fixed 1200 x 1500",
        };
        let names = self.type_names(category);
        // A wall that names no type is a plain one, whatever curtain wall sorts first.
        let plain = |n: &&&str| !self.types.wall.get(**n).is_some_and(|t| t.curtain.is_some());
        names.iter().find(|n| **n == preferred).or(names.iter().find(plain)).or(names.first()).copied()
    }

    /// The family and type a new door or window gets in an interface that places families: the project's single door or fixed window
    /// at their usual size, else its first family of the category and that family's first type.
    pub fn default_family(&self, category: &str) -> Option<(&str, &str)> {
        let (kind, usual, size) = match crate::cmd_helpers::category(category).as_str() {
            "door" => (crate::family::Category::Door, "Single Door", "900 x 2100"),
            "window" => (crate::family::Category::Window, "Fixed Window", "1200 x 1500"),
            _ => return None,
        };
        let usual = self.language.word(usual);
        let (name, family) = self
            .families
            .get_key_value(usual)
            .filter(|(_, f)| f.category == kind)
            .or_else(|| self.families.iter().find(|(_, f)| f.category == kind))?;
        let ty = family.types.get_key_value(size).or_else(|| family.types.iter().next())?.0;
        Some((name.as_str(), ty.as_str()))
    }

    /// The size of a door or window and its default sill: its type's, or its family's `Width`, `Height` and
    /// `Sill Height` for the type it is, in its wall, with the values it holds of its own; or why it has none.
    pub fn opening_dims(&self, e: &Element) -> Result<OpeningType, String> {
        let (Element::Door(o) | Element::Window(o)) = e else { return Err(format!("{} isn't a door or a window", e.category())) };
        let is_door = matches!(e, Element::Door(_));
        let Some(name) = &o.family else {
            let types = if is_door { &self.types.door } else { &self.types.window };
            return types.get(&o.type_name).copied().ok_or_else(|| {
                let names: Vec<&str> = types.keys().map(String::as_str).collect();
                format!("type `{}` doesn't exist (there are: {})", o.type_name, names.join(", "))
            });
        };
        let f = self.families.get(name).ok_or_else(|| {
            let names: Vec<&str> =
                self.families.iter().filter(|(_, f)| Some(f.category) == e.hosted_category()).map(|(n, _)| n.as_str()).collect();
            format!("family `{name}` doesn't exist (there are: {})", names.join(", "))
        })?;
        if Some(f.category) != e.hosted_category() {
            return Err(format!("family `{name}` isn't a {} family", e.category()));
        }
        let wall = self.wall(o.host).map_or(crate::family::DEFAULT_WALL, |w| self.thickness(w));
        let values = f.values_in(&o.type_name, &o.params, wall)?;
        let number = |key: &str| match values.get(key) {
            Some(crate::family::Val::Number(x)) => Some(*x),
            _ => None,
        };
        let need = |key: &str| number(key).ok_or_else(|| format!("family `{name}` has no length `{key}`"));
        Ok(OpeningType {
            width: need(crate::family::WIDTH)?,
            height: need(crate::family::HEIGHT)?,
            sill: number(crate::family::SILL).unwrap_or(if is_door { 0.0 } else { 900.0 }),
            operation: f.operation,
        })
    }

    /// How a door of this family or project type opens, when the model knows it.
    pub(super) fn door_operation(&self, family: Option<&str>, type_name: &str) -> Option<Option<Operation>> {
        match family {
            Some(name) => self.families.get(name).filter(|f| f.category == crate::family::Category::Door).map(|f| f.operation),
            None => self.types.door.get(type_name).map(|t| t.operation),
        }
    }

    /// Whether this door has one swinging leaf. A door without a declared operation swings by default,
    /// as it does in IFC. Read the chosen family or project type without building its geometry.
    pub fn single_swing_door(&self, family: Option<&str>, type_name: &str) -> bool {
        matches!(self.door_operation(family, type_name), Some(None | Some(Operation::Swing)))
    }

    /// What a door of this family or project type can flip: a swing door's hinge and face; another operation's
    /// leaves slide, fold or stay put, and flip nothing.
    pub fn door_flips(&self, family: Option<&str>, type_name: &str) -> Flips {
        match self.door_operation(family, type_name) {
            Some(Some(operation)) if operation != Operation::Swing => Flips::default(),
            _ => Flips { hand: true, facing: true },
        }
    }

    /// What an element can flip, as `flip` and the Space key offer it: a door's as its type says, a window's face
    /// until its family's control arrows say more. `None` for what isn't a door or a window.
    pub fn opening_flips(&self, e: &Element) -> Option<Flips> {
        match e {
            Element::Door(o) => Some(self.door_flips(o.family.as_deref(), &o.type_name)),
            Element::Window(_) => Some(Flips { hand: false, facing: true }),
            _ => None,
        }
    }

    /// The type of a door or window.
    pub fn opening_type(&self, e: &Element) -> Option<OpeningType> {
        self.opening_dims(e).ok()
    }

    /// The hole a door or a window cuts in its wall, when the cut plane at height `cut` passes through it: what a plan or
    /// a section shows of the opening at that height, and nothing for a window whose sill is over the plane or a door
    /// whose head is under it. None too when its wall or its type is gone.
    pub fn opening_hole(&self, e: &Element, cut: f64) -> Option<crate::walls::Hole> {
        let (Element::Door(o) | Element::Window(o)) = e else { return None };
        let h = crate::walls::hole(self, self.wall(o.host)?, e, o)?;
        (h.bottom <= cut && cut < h.top).then_some(h)
    }

    /// Where a door's or window's family's axes lie: the point in plan of their zero, the datums' crossing, the way the wall
    /// runs there, and its height. Its insertion point is in the middle of its wall at `offset` along it, `sill` up it, and
    /// the family stands by its origin there ([`Model::opening_placement`]); while the datums define the origin, that is the
    /// middle of the opening.
    pub fn opening_frame(&self, o: &Opening) -> Option<(P2, P2, f64)> {
        let placed = self.opening_placement(o)?;
        let u = placed.axes[0];
        Some((P2(placed.origin[0], placed.origin[1]), P2(u[0], u[1]), placed.origin[2]))
    }

    /// A door's or a window's family's axes in the model, as its pieces have them, the opening's flips taken already
    /// ([`Model::opening_local`]): its insertion point in the middle of its wall at `offset` along its line and `sill` up from
    /// its base, x along the wall there, y across it, z up; the family placed by its origin there
    /// ([`crate::hosting::Placement::by_origin`]). In a slanted wall, a slanted one ([`Opening::slanted`]) stands where the wall
    /// has leant to at its sill, its z leaning with the wall ([`Model::opening_lean`]), so it stays in the wall all the way up;
    /// a vertical one stands upright where the wall has leant to halfway up it.
    pub fn opening_placement(&self, o: &Opening) -> Option<crate::hosting::Placement> {
        self.opening_placement_as(o, o.slanted)
    }

    /// [`Model::opening_placement`] for `o` slanted or not: slanted, what its voids stand in, leaning with the wall so they cut
    /// it the same whichever way the opening stands.
    pub(super) fn opening_placement_as(&self, o: &Opening, slanted: bool) -> Option<crate::hosting::Placement> {
        let w = self.wall(o.host)?;
        let sill = self.own_base(w) + o.sill;
        let across = if slanted || w.slant == 0.0 { sill } else { sill + self.opening_rise(o) / 2.0 };
        let axis = walls::Axis::of(w);
        let (at, u) = (axis.at(o.offset, walls::centre(self, w) + walls::lean(self, w, across)), axis.tangent(o.offset));
        let n = u.perp();
        let lean = if slanted { self.host_lean(o) } else { 0.0 };
        let insertion = [at.0, at.1, sill];
        Some(crate::hosting::Placement::by_origin(
            insertion,
            [[u.0, u.1, 0.0], [n.0, n.1, 0.0], [lean * n.0, lean * n.1, 1.0]],
            true,
            self.opening_origin(o),
        ))
    }

    /// A door's or window's height, as its type or family says; 0 where neither does.
    pub(super) fn opening_rise(&self, o: &Opening) -> f64 {
        let Some(name) = &o.family else {
            return self.types.door.get(&o.type_name).or_else(|| self.types.window.get(&o.type_name)).map_or(0.0, |t| t.height);
        };
        let wall = self.wall(o.host).map_or(crate::family::DEFAULT_WALL, |w| self.thickness(w));
        match self.families.get(name).and_then(|f| f.values_in(&o.type_name, &o.params, wall).ok()) {
            Some(v) => match v.get(crate::family::HEIGHT) {
                Some(crate::family::Val::Number(h)) => *h,
                _ => 0.0,
            },
            None => 0.0,
        }
    }

    /// How far a door or window moves across its wall for each mm it rises: a slanted one, its slanted wall's lean, which it
    /// leans with, so it stays in the wall all the way up; 0 for a vertical one and in an upright wall.
    pub fn opening_lean(&self, o: &Opening) -> f64 {
        if o.slanted { self.host_lean(o) } else { 0.0 }
    }

    /// How far door or window `o`'s wall moves across for each mm it rises: 0 upright.
    pub fn host_lean(&self, o: &Opening) -> f64 {
        self.wall(o.host).map_or(0.0, |w| walls::lean(self, w, self.own_base(w) + 1.0) - walls::lean(self, w, self.own_base(w)))
    }

    /// The origin of door or window `o`'s family in its own axes, flipped as the opening is: none (the datums' crossing) for
    /// one of a project type.
    pub fn opening_origin(&self, o: &Opening) -> [f64; 3] {
        let Some(f) = o.family.as_ref().and_then(|n| self.families.get(n)) else { return [0.0; 3] };
        let [x, y, z] = f.origin();
        let (fx, fy) = (if o.flip_hand { -1.0 } else { 1.0 }, if o.flip_facing { -1.0 } else { 1.0 });
        [fx * x + 0.0, fy * y + 0.0, z]
    }

    /// Where door or window `o`'s opening is in its wall: how far along its line its middle is, and how far up from its base
    /// its bottom is. Its family's datums, Center (Left/Right) and Ref. Level, are the opening's middle and bottom, so this is
    /// `offset` and `sill` until a plane of the family's own takes the origin over (O1).
    pub fn opening_middle(&self, o: &Opening) -> (f64, f64) {
        let [x, _, z] = self.opening_origin(o);
        if x == 0.0 && z == 0.0 {
            return (o.offset, o.sill);
        }
        (o.offset - x, o.sill - z)
    }

    /// A door's or window's family's solids and the lines its plan draws, in the family's own axes, turned out with
    /// the opening's flips as mirror images (its hinge on the other jamb, its swing to the wall's other side);
    /// Project-owned industrial doors use the same pieces for their generated equipment; none for an ordinary project type
    /// or a family that doesn't build.
    pub fn opening_local(&self, e: &Element) -> Option<(Vec<Piece>, Vec<crate::family::Tagged>)> {
        self.opening_local_at(e, None)
    }

    /// [`Model::opening_local`], its marks those a plan at `detail` draws if it says.
    pub(super) fn opening_local_at(
        &self,
        e: &Element,
        detail: Option<crate::graphics::Detail>,
    ) -> Option<(Vec<Piece>, Vec<crate::family::Tagged>)> {
        let (Element::Door(o) | Element::Window(o)) = e else { return None };
        let (pieces, marks) = if let Some(name) = &o.family {
            let f = self.families.get(name)?;
            let values = f.values_in(&o.type_name, &o.params, self.thickness(self.wall(o.host)?)).ok()?;
            let marks = match detail {
                Some(d) => f.marks_in(&values, d),
                None => f.marks_tagged(&values),
            };
            (f.pieces(&values).ok()?, marks.ok()?)
        } else {
            let t = self.opening_type(e)?;
            let operation = t.operation.filter(|op| matches!(e, Element::Door(_)) && op.industrial())?;
            let face = self.thickness(self.wall(o.host)?) / 2.0;
            (crate::doors::pieces(operation, t.width, t.height, face, self.language.word("Metal")).ok()?, Vec::new())
        };
        let (fx, fy) = (if o.flip_hand { -1.0 } else { 1.0 }, if o.flip_facing { -1.0 } else { 1.0 });
        let mirrored = fx * fy < 0.0;
        let flip = |p: [f64; 3]| [fx * p[0] + 0.0, fy * p[1] + 0.0, p[2]];
        let pieces = pieces
            .into_iter()
            .map(|pc| {
                let tris =
                    pc.tris.iter().map(|[a, b, c]| if mirrored { [flip(*a), flip(*c), flip(*b)] } else { [flip(*a), flip(*b), flip(*c)] });
                let outline: Vec<P2> = pc.outline.iter().map(|q| P2(fx * q.0 + 0.0, fy * q.1 + 0.0)).collect();
                let holes = pc
                    .holes
                    .iter()
                    .map(|h| {
                        let h: Vec<P2> = h.iter().map(|q| P2(fx * q.0 + 0.0, fy * q.1 + 0.0)).collect();
                        if mirrored { h.into_iter().rev().collect() } else { h }
                    })
                    .collect();
                Piece { tris: tris.collect(), outline: if mirrored { outline.into_iter().rev().collect() } else { outline }, holes, ..pc }
            })
            .collect();
        let marks = marks.iter().map(|(k, sub)| (k.map(|q| P2(fx * q.0 + 0.0, fy * q.1 + 0.0)), *sub)).collect();
        Some((pieces, marks))
    }

    /// The voids a door's or window's family cuts its wall with ([`crate::family::Family::host_voids`]), in the family's own
    /// axes turned out with the opening's flips as [`Model::opening_local`]'s solids are; none for one that isn't of a family,
    /// has none, or doesn't build, whose wall the rectangle of its width and height cuts.
    pub fn opening_voids_local(&self, e: &Element) -> Vec<Vec<[crate::view3d::P3; 3]>> {
        let (Element::Door(o) | Element::Window(o)) = e else { return Vec::new() };
        let Some(f) = o.family.as_ref().and_then(|n| self.families.get(n)) else { return Vec::new() };
        if !f.category.hosted() || !f.forms.iter().any(|x| x.void) {
            return Vec::new();
        }
        let Some(w) = self.wall(o.host) else { return Vec::new() };
        let Ok(voids) = f.values_in(&o.type_name, &o.params, self.thickness(w)).and_then(|v| f.host_voids(&v)) else {
            return Vec::new();
        };
        let (fx, fy) = (if o.flip_hand { -1.0 } else { 1.0 }, if o.flip_facing { -1.0 } else { 1.0 });
        let flip = |p: [f64; 3]| [fx * p[0] + 0.0, fy * p[1] + 0.0, p[2]];
        let mirrored = fx * fy < 0.0;
        voids
            .into_iter()
            .map(|v| {
                v.iter().map(|[a, b, c]| if mirrored { [flip(*a), flip(*c), flip(*b)] } else { [flip(*a), flip(*b), flip(*c)] }).collect()
            })
            .collect()
    }

    /// [`Model::opening_voids_local`] where the opening stands, in the model's own axes.
    pub fn opening_voids(&self, e: &Element) -> Vec<Vec<[crate::view3d::P3; 3]>> {
        let (Element::Door(o) | Element::Window(o)) = e else { return Vec::new() };
        let Some(placed) = self.opening_placement_as(o, true) else { return Vec::new() };
        self.opening_voids_local(e).into_iter().map(|v| v.iter().map(|t| t.map(|p| placed.place(p))).collect()).collect()
    }

    /// A door's or window's family's solids where it stands, in the model's own axes: each form's triangles, its
    /// outline seen from above, and what it reaches from and to, over the level.
    pub fn opening_pieces(&self, e: &Element) -> Vec<Piece> {
        let (Element::Door(o) | Element::Window(o)) = e else { return Vec::new() };
        let (Some((pieces, _)), Some(placed)) = (self.opening_local(e), self.opening_placement(o)) else { return Vec::new() };
        pieces.iter().map(|pc| placed.piece(pc)).collect()
    }

    /// The marks a door's or window's family draws in plan, where it stands, each with the subcategory it is drawn in
    /// (`dooropening`; none, its category).
    pub fn opening_marks(&self, e: &Element) -> Vec<crate::family::Tagged> {
        self.opening_marks_at(e, None)
    }

    /// [`Model::opening_marks`] that a plan at detail level `detail` draws ([`crate::family::Family::marks_in`]).
    pub fn opening_marks_in(&self, e: &Element, detail: crate::graphics::Detail) -> Vec<crate::family::Tagged> {
        self.opening_marks_at(e, Some(detail))
    }

    pub(super) fn opening_marks_at(&self, e: &Element, detail: Option<crate::graphics::Detail>) -> Vec<crate::family::Tagged> {
        let (Element::Door(o) | Element::Window(o)) = e else { return Vec::new() };
        let (Some((_, marks)), Some(placed)) = (self.opening_local_at(e, detail), self.opening_placement(o)) else { return Vec::new() };
        let place = |q: P2| {
            let p = placed.place([q.0, q.1, 0.0]);
            P2(p[0], p[1])
        };
        marks.iter().map(|(k, sub)| (k.map(place), *sub)).collect()
    }

    /// The level an element stands on: a door's or window's is its wall's, a tag's its door's or
    /// window's. Levels and grids stand on none.
    /// The box a framing system occupies: its own `envelope` when it has one, else its host's, its path's, its members'
    /// corners, or the box at its `at` point. None where it has nothing to place it by.
    pub fn framing_system_box(&self, sys: &FramingSystem) -> Option<([f64; 3], [f64; 3])> {
        if let Some([lo, hi]) = sys.envelope {
            return Some((lo, hi));
        }
        let mut pts: Vec<[f64; 3]> = Vec::new();
        let mut z: Option<(f64, f64)> = None;
        if let Some(host) = sys.host.and_then(|g| self.elements.id(g)) {
            match self.elements.get(host) {
                Some(Element::Wall(w)) => {
                    let ring = crate::walls::outline(self, host);
                    z = Some((self.base_z(w), self.top_z(w)));
                    pts.extend(ring.iter().map(|q| [q.0, q.1, 0.0]));
                }
                Some(Element::Floor(f)) => {
                    z = Some((
                        self.elevation(f.level),
                        self.elevation(f.level) + self.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness),
                    ));
                    pts.extend(f.boundary.iter().map(|q| [q.0, q.1, 0.0]));
                }
                Some(Element::Roof(r)) => {
                    z = Some((
                        self.elevation(r.level),
                        self.elevation(r.level) + self.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness),
                    ));
                    pts.extend(self.roof_outline(r).iter().map(|q| [q.0, q.1, 0.0]));
                }
                Some(Element::Ceiling(c)) => {
                    z = Some((self.elevation(c.level) + c.offset, self.elevation(c.level) + c.offset));
                    pts.extend(c.boundary.iter().map(|q| [q.0, q.1, 0.0]));
                }
                _ => {}
            }
        }
        if let Some(outline) = &sys.outline
            && outline.len() >= 3
        {
            pts.clear();
            pts.extend(outline.iter().map(|q| [q.0, q.1, 0.0]));
            z = z.or(Some((0.0, 300.0)));
        }
        if pts.is_empty()
            && let Some([a, b]) = sys.path
        {
            z = Some((0.0, 300.0));
            pts = vec![[a.0, a.1, 0.0], [b.0, b.1, 0.0]];
        }
        if pts.is_empty() {
            for g in &sys.members {
                if let Some(Element::FramingMember(mb)) = self.elements.get(*g) {
                    pts.extend(mb.corners());
                }
            }
        }
        // No contour, host, path or members: no box to show, as a system just made to draw its contour.
        let first = *pts.first()?;
        let (mut lo, mut hi) = (first, first);
        for p in &pts {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        if let Some((bottom, top)) = z {
            lo[2] = lo[2].min(bottom);
            hi[2] = hi[2].max(top);
        }
        // A point or a line still needs a box a person can see: at least a hand's width each way.
        for i in 0..3 {
            if hi[i] - lo[i] < 100.0 {
                let mid = (lo[i] + hi[i]) / 2.0;
                lo[i] = mid - 50.0;
                hi[i] = mid + 50.0;
            }
        }
        Some((lo, hi))
    }

    /// The level a framing member belongs to: its host's, else the highest one at or below its lowest end; none without a
    /// level there.
    pub fn framing_member_level(&self, mb: &FramingMember) -> Option<Guid> {
        if let Some(h) = mb.host.and_then(|h| self.elements.get(h)) {
            return self.level_of(h);
        }
        let low = mb.start[2].min(mb.end[2]);
        self.levels()
            .into_iter()
            .filter(|(_, l)| l.elevation <= low + TOL)
            .max_by(|(_, a), (_, b)| a.elevation.total_cmp(&b.elevation))
            .map(|(id, _)| self.guid(id))
    }

    /// The mass of a framing system's members, kg: those whose `system` is `system`, summed; none without any density.
    pub fn framing_system_mass(&self, system: Guid) -> Option<f64> {
        let mut any = false;
        let sum = self
            .elements
            .values()
            .filter_map(|e| match e {
                Element::FramingMember(mb) if mb.system == Some(system) => mb.mass().inspect(|_| any = true),
                _ => None,
            })
            .sum::<f64>();
        any.then_some(sum)
    }

    pub fn level_of(&self, e: &Element) -> Option<Guid> {
        let wall_level = |o: &Opening| self.wall(o.host).map(|w| w.level);
        match e {
            Element::PointCloud(pc) => Some(pc.level),
            Element::CadImport(ci) => Some(ci.level),
            Element::Image(im) => Some(im.level),
            Element::ModelGroup(g) => Some(g.level),
            Element::Wall(w) => Some(w.level),
            Element::Floor(f) => Some(f.level),
            Element::Ceiling(c) => Some(c.level),
            Element::Shaft(sh) => Some(sh.level),
            Element::Mass(ms) => Some(ms.level),
            Element::Toposolid(t) => Some(t.level),
            Element::Room(r) => Some(r.level),
            Element::RoomSeparator(rs) => Some(rs.level),
            Element::PropertyLine(pl) => Some(pl.level),
            Element::Rebar(rb) => Some(rb.level),
            Element::Dimension(d) => Some(d.level),
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => Some(c.level),
            run_arm!(r) => Some(r.level),
            Element::Component(c) => Some(c.level),
            // A framing member's or system's: its host's level, else the highest level at or below its lowest end.
            Element::FramingMember(mb) => self.framing_member_level(mb),
            Element::FramingSystem(sys) => sys.host.and_then(|h| self.elements.get(h)).and_then(|e| self.level_of(e)),
            Element::Stair(st) => Some(st.level),
            Element::Ramp(r) => Some(r.level),
            // On a stair or a ramp, its host's.
            Element::Railing(r) => r.host.and_then(|h| self.elements.get(h)).and_then(|e| self.level_of(e)).or(Some(r.level)),
            Element::Roof(r) => Some(r.level),
            Element::Door(o) | Element::Window(o) => wall_level(o),
            Element::Tag(t) => self.elements.get(t.host).filter(|h| !matches!(h, Element::Tag(_))).and_then(|h| self.level_of(h)),
            // On the board's level: its plan is where it is drawn.
            Element::Circuit(c) => self.elements.get(c.panel).filter(|h| matches!(h, Element::Component(_))).and_then(|h| self.level_of(h)),
            // Notes, annotation symbols and spot elevations in a level's plan.
            Element::Text(Note { view, .. })
            | Element::Annotation(Annotation { view, .. })
            | Element::Table(crate::table::Table { view, .. })
            | Element::NorthArrow(NorthArrow { view, .. })
            | Element::Spot(Spot { view, .. })
            | Element::DetailLine(DetailLine { view, .. })
            | Element::FilledRegion(FilledRegion { view, .. })
            | Element::DetailGroup(DetailGroup { view, .. })
            | Element::RepeatingDetail(RepeatingDetail { view, .. }) => self.plan_level(*view).map(|l| self.guid(l)),
            // A plan view stands on its level: it goes with it.
            Element::PlanView(v) => Some(v.level),
            Element::Level(_)
            | Element::Grid(_)
            | Element::RefPlane(_)
            | Element::Section(_)
            | Element::Elevation(_)
            | Element::Sheet(_)
            | Element::Viewport(_)
            | Element::Schedule(_)
            | Element::PanelSchedule(_)
            | Element::RebarDetail(_)
            | Element::Link(_)
            | Element::ProjectInfo(_)
            | Element::Dimension3D(_)
            | Element::DetailView(_)
            | Element::View3D(_) => None,
        }
    }

    /// From a base level and offset up to a top level, or `height` above the base: bottom and top.
    pub fn span(&self, level: impl Key, base_offset: f64, top_level: Option<Guid>, height: f64) -> (f64, f64) {
        let base = self.elevation(level) + base_offset;
        (base, top_level.map_or(base + height, |t| self.elevation(t)))
    }

    /// Column `e`'s lowest base and highest top (a structural column's, a footing's): by its constraints, or on and under what it's
    /// attached to. Everything that reads a column's heights comes here. (0, 0) for what isn't one.
    pub fn column_span(&self, e: &Element) -> (f64, f64) {
        let Some(col) = e.column() else { return (0.0, 0.0) };
        walls::column_heights(self, e, col)
    }

    /// Its base by its level and offset, whatever it's attached to.
    pub fn column_own_base(&self, col: &Column) -> f64 {
        self.elevation(col.level) + col.base_offset
    }

    /// Its top by its top constraint, whatever it's attached to: its top level and offset, or its base and height.
    pub fn column_own_top(&self, col: &Column) -> f64 {
        col.top_level.map_or(self.column_own_base(col) + col.height, |t| self.elevation(t) + col.top_offset)
    }

    /// Whether the horizontal plane at height `z` passes through mass `ms`.
    pub fn mass_cut_by(&self, ms: &Mass, z: f64) -> bool {
        let (bottom, top) = self.span(ms.level, ms.base_offset, ms.top_level, ms.height);
        bottom <= z && z < top
    }

    /// The outline of mass `ms` at height `z`: its footprint, or when it's lofted each corner that far along its straight way
    /// to its twin in the top outline.
    pub fn mass_outline(&self, ms: &Mass, z: f64) -> Vec<P2> {
        if !ms.lofted() {
            return ms.footprint();
        }
        let (bottom, top) = self.span(ms.level, ms.base_offset, ms.top_level, ms.height);
        let t = if top > bottom { ((z - bottom) / (top - bottom)).clamp(0.0, 1.0) } else { 0.0 };
        crate::massing::ring_at(&ms.footprint(), &ms.top_ring(), t)
    }

    /// The volume of mass `ms` between heights `from` and `to`, mm³. Its cross section's area is a quadratic of the height, so
    /// Simpson's rule gives it exactly.
    pub fn mass_volume(&self, ms: &Mass, from: f64, to: f64) -> f64 {
        let area = |z: f64| geom::area(&self.mass_outline(ms, z)).abs();
        (to - from) / 6.0 * (area(from) + 4.0 * area((from + to) / 2.0) + area(to))
    }

    /// The levels a mass crosses, lowest first: from its base up to, not including, its top. Each with its elevation and how
    /// far the mass goes up from there, to the next of them or its top: what its floor there holds.
    pub fn mass_slices(&self, ms: &Mass) -> Vec<(Id, f64, f64)> {
        let (bottom, top) = self.span(ms.level, ms.base_offset, ms.top_level, ms.height);
        let crossed: Vec<(Id, f64)> =
            self.levels().into_iter().map(|(id, l)| (id, l.elevation)).filter(|(_, z)| *z >= bottom - TOL && *z < top - TOL).collect();
        crossed.iter().enumerate().map(|(i, (id, z))| (*id, *z, crossed.get(i + 1).map_or(top, |next| next.1) - z)).collect()
    }

    /// A stair's flight: how many risers, how high each is, and how long its runs are together
    /// (a tread less each, the last riser of each climbing onto a landing or the floor above).
    pub fn flight(&self, st: &Stair) -> (u32, f64, f64) {
        // A multistorey stair is the stair of its first storey.
        let rise = self.storeys(st).first().map_or(0.0, |s| s.2);
        self.flight_of(st, rise)
    }

    /// The storeys a stair climbs, lowest first: the level each stands on, its height, and how far up the next is. One,
    /// from its level to its top, unless it is multistorey: then one from each level it passes.
    pub fn storeys(&self, st: &Stair) -> Vec<(Guid, f64, f64)> {
        let (base, top) = self.stair_span(st);
        if !st.multistorey || st.top_level.is_none() {
            return vec![(st.level, base, top - base)];
        }
        // Its foot on its own level, its base offset over it; then each level it passes.
        let crossed: Vec<(Guid, f64)> = std::iter::once((st.level, base))
            .chain(
                (self.levels().into_iter())
                    .map(|(id, l)| (self.guid(id), l.elevation))
                    .filter(|(g, z)| *g != st.level && *z > base + TOL && *z < top - TOL),
            )
            .collect();
        crossed.iter().enumerate().map(|(i, (g, z))| (*g, *z, crossed.get(i + 1).map_or(top, |next| next.1) - z)).take(200).collect()
    }

    /// Where a stair's foot and its top are: its level and its top level, each less its offset (an offset is how far
    /// below the level). A stair of no top level is `height` over its foot.
    pub fn stair_span(&self, st: &Stair) -> (f64, f64) {
        let base = self.elevation(st.level) - st.base_offset;
        (base, st.top_level.map_or(base + st.height, |t| self.elevation(t) - st.top_offset))
    }

    /// A stair's flight over a storey `rise` high: its risers, how high each is, and how long its runs are together.
    pub fn flight_of(&self, st: &Stair, rise: f64) -> (u32, f64, f64) {
        // A stair drawn by hand has the risers drawn, its length from each to the next.
        if !st.sketch.is_empty() {
            let n = u32::try_from(st.sketch.len()).unwrap_or(u32::MAX);
            let length: f64 = st.sketch.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0.0, |(a, b)| a.mid().dist(b.mid()))).sum();
            return (n, rise / f64::from(n), length);
        }
        // Not a number, or less than one, is none.
        let n = (rise / st.riser - 1e-9).ceil().clamp(0.0, 1e6) as u32;
        let each = if n > 0 { rise / f64::from(n) } else { 0.0 };
        let runs = u32::try_from(st.landings.len()).unwrap_or(u32::MAX).saturating_add(1);
        // A spiral's length is its middle line's.
        if let Some(sp) = st.spiral {
            let treads = f64::from(n.saturating_sub(1));
            let length = if sp.sweep > 0.0 { sp.radius.abs() * sp.sweep.to_radians() } else { treads * st.tread };
            return (n, each, length);
        }
        let wound = st.landings.iter().fold(0u32, |a, l| a.saturating_add(l.wound()).saturating_add(l.balance.saturating_mul(2)));
        (n, each, f64::from(n.saturating_sub(runs).saturating_sub(wound)) * st.tread)
    }

    /// A roof's outline in plan: its footprint, or the rectangle its extrusion sweeps, counter-clockwise.
    pub fn roof_outline(&self, r: &Roof) -> Vec<P2> {
        match &r.extrusion {
            Some(x) => {
                let (o, u) = (x.line[0], (x.line[1] - x.line[0]).unit());
                let (a0, a1) = (x.profile.first().map_or(0.0, |p| p.0), x.profile.last().map_or(0.0, |p| p.0));
                ccw(&[(a0, x.from), (a1, x.from), (a1, x.to), (a0, x.to)].map(|(a, c)| o + u * a + u.perp() * c))
            }
            None => ccw(&r.boundary),
        }
    }

    /// How far a roof's top lies over its underside where that's in `plane`: its type's thickness, square to the plane; a
    /// shaped roof's, plumb, so its planes meet underneath as they do on top.
    pub fn roof_rise(&self, r: &Roof, plane: &walls::Plane) -> f64 {
        let thickness = self.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness);
        if r.shape.is_empty() { thickness * plane.g.dot(plane.g).sqrt().hypot(1.0) } else { thickness }
    }

    /// A flat roof's top as shape editing sees it: a floor over its footprint, its courtyards and openings as openings, at
    /// its top (its type's thickness over its base), with its shape. Its points' heights, picks, labels and checks are then
    /// a floor's; `roof_faces` lays its underside the thickness below.
    pub fn roof_as_floor(&self, r: &Roof) -> Floor {
        Floor {
            imported: None,
            type_name: String::new(),
            level: r.level,
            boundary: ccw(&r.boundary),
            openings: r.courtyards.iter().chain(&r.openings).cloned().collect(),
            offset: r.offset + self.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness),
            slope: 0.0,
            arrow: None,
            structural: false,
            pattern_origin: P2::default(),
            pattern_angle: 0.0,
            sketch: Vec::new(),
            shape: r.shape.clone(),
            framing: None,
            framing_angle: None,
            params: BTreeMap::new(),
        }
    }

    /// A toposolid's top as shape editing sees it: a floor over its boundary, at its flat top (its level plus `offset`), with
    /// its shape. Its points' heights, picks, labels and checks are then a floor's; `toposolid_solid` lays its bottom its
    /// thickness under.
    pub fn toposolid_as_floor(&self, t: &Toposolid) -> Floor {
        Floor {
            imported: None,
            type_name: String::new(),
            level: t.level,
            boundary: ccw(&t.boundary),
            openings: Vec::new(),
            offset: t.offset,
            slope: 0.0,
            arrow: None,
            structural: false,
            pattern_origin: P2::default(),
            pattern_angle: 0.0,
            sketch: Vec::new(),
            shape: t.shape.clone(),
            framing: None,
            framing_angle: None,
            params: BTreeMap::new(),
        }
    }

    /// Element `id` as shape editing works on it: a floor as it is, a flat roof by footprint as `roof_as_floor` sees it, or
    /// a toposolid as `toposolid_as_floor` sees it. None for anything else, or with why for a roof that can't take a shape.
    pub fn shapeable(&self, id: impl Key) -> Result<Floor, String> {
        match self.elements.get(id) {
            Some(Element::Floor(f)) => Ok(f.clone()),
            Some(Element::Roof(r)) => match r.unshapeable() {
                Some(why) => Err(why.into()),
                None => Ok(self.roof_as_floor(r)),
            },
            Some(Element::Toposolid(t)) => Ok(self.toposolid_as_floor(t)),
            _ => Err("only floors, flat roofs and toposolids have shapes".into()),
        }
    }

    /// A roof's slopes. Over its footprint, flat at its base, or each edge but its gables sloping
    /// up from its eaves until the slopes meet (the footprint's straight skeleton), round its
    /// courtyards too; or its extrusion's profile, each stretch swept across. Where it runs into
    /// the roof it joins, it ends at that one's top.
    pub fn roof_faces(&self, r: &Roof) -> Result<Vec<Slope>, String> {
        self.roof_faces_indexed(r).map(|faces| faces.into_iter().map(|(_, face)| face).collect())
    }

    /// A pitched footprint's faces with the source edge that defines each plane. The index follows
    /// `Roof::edges`, including courtyards, regardless of winding; joined pieces keep the same owner.
    /// Flat, shaped and extrusion roofs have no slope-defining footprint edge.
    pub fn roof_faces_by_edge(&self, r: &Roof) -> Result<Vec<(usize, Slope)>, String> {
        self.roof_faces_indexed(r).map(|faces| faces.into_iter().filter_map(|(edge, face)| edge.map(|edge| (edge, face))).collect())
    }

    pub(super) fn roof_faces_indexed(&self, r: &Roof) -> Result<Vec<(Option<usize>, Slope)>, String> {
        let base = self.elevation(r.level) + r.offset;
        let faces = match &r.extrusion {
            Some(x) => {
                let (o, u) = (x.line[0], (x.line[1] - x.line[0]).unit());
                x.profile
                    .windows(2)
                    .filter_map(|w| match *w {
                        [a, b] if b.0 > a.0 => {
                            let k = (b.1 - a.1) / (b.0 - a.0);
                            let plane = walls::Plane { z: base + a.1 - k * (a.0 + o.dot(u)), g: u * k };
                            let ring = [(a.0, x.from), (b.0, x.from), (b.0, x.to), (a.0, x.to)].map(|(s, c)| o + u * s + u.perp() * c);
                            Some((None, (vec![ring.to_vec()], plane)))
                        }
                        _ => None,
                    })
                    .collect()
            }
            // A shaped one's top in planes (as a floor's, through `roof_as_floor`), its underside its thickness below.
            None if r.slope == 0.0
                && !r.shape.is_empty()
                && let Ok(planes) = self.shape_planes(&self.roof_as_floor(r)) =>
            {
                let thickness = self.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness);
                planes.into_iter().map(|(loops, plane)| (None, (loops, walls::Plane { z: plane.z - thickness, ..plane }))).collect()
            }
            None if r.slope == 0.0 => {
                let courtyards = r.courtyards.iter().map(|c| ccw(c).into_iter().rev().collect());
                vec![(None, (std::iter::once(ccw(&r.boundary)).chain(courtyards).collect(), walls::Plane::flat(base)))]
            }
            None => {
                // Its outline counter-clockwise and its courtyards clockwise, the roof to the left of
                // every edge; its edges left upright, counted the other way round on a ring turned round.
                let up = self.roof_uprights(r)?;
                let own = r.edge_slopes();
                // Each edge's number as the footprint gives it, and how steeply it rises: tan of its slope.
                let (mut rings, mut numbers) = (Vec::new(), Vec::new());
                for (k, given) in std::iter::once(&r.boundary).chain(&r.courtyards).enumerate() {
                    let (n, first) = (given.len(), numbers.len());
                    let turn = (geom::area(given) < 0.0) == (k == 0);
                    rings.push(if turn { given.iter().rev().copied().collect() } else { given.clone() });
                    numbers.extend((0..n).map(|i| first + if turn { (2 * n - 2 - i) % n } else { i }));
                }
                if !(3..=MAX_ROOF_POINTS).contains(&numbers.len()) {
                    let n = numbers.len();
                    return Err(format!("a pitched roof's footprint has 3 to {MAX_ROOF_POINTS} points, courtyards and all, not {n}"));
                }
                let tans: Vec<f64> = numbers.iter().map(|k| own.get(*k).copied().unwrap_or(r.slope).to_radians().tan()).collect();
                // An edge moves in as fast as its slope is shallow, run over rise, scaled so the shallowest is 1: each moves as far
                // as it takes to rise as high as the others, and the eaves are level. Edges all at the roof's slope move at 1.
                let runs: Vec<f64> = tans.iter().map(|t| 1.0 / t).collect();
                let peak = runs.iter().copied().fold(0.0, f64::max);
                let alike = r.slopes.iter().all(|s| *s <= 0.0);
                if !alike && !(peak.is_finite() && peak > 0.0) {
                    return Err("a slope of an edge is too shallow to work out where the slopes meet".into());
                }
                let speeds: Vec<f64> = numbers
                    .iter()
                    .zip(&runs)
                    .map(|(k, run)| {
                        if up.get(*k) == Some(&true) {
                            0.0
                        } else if alike {
                            1.0
                        } else {
                            run / peak
                        }
                    })
                    .collect();
                let eave = self.roof_eave_height(r);
                let skeleton = crate::skeleton::faces(&rings, &speeds)?;
                rings
                    .iter()
                    .flat_map(|ring| geom::ring_edges(ring))
                    .zip(skeleton)
                    .zip(tans)
                    .zip(numbers)
                    .filter_map(|((((a, b), face), tan), edge)| {
                        let inward = (b - a).unit().perp();
                        let plane = walls::Plane { z: eave - tan * a.dot(inward), g: inward * tan };
                        let loops: Vec<Vec<P2>> = face.into_iter().map(|l| l.into_iter().map(|(p, _)| p).collect()).collect();
                        loops.first().is_some_and(|l| l.len() >= 3).then_some((Some(edge), (loops, plane)))
                    })
                    .collect()
            }
        };
        let Some(h) = r.join else { return Ok(faces) };
        let host = match self.elements.get(h) {
            Some(Element::Roof(host)) if host.join.is_none() => host,
            _ => return Err(format!("it joins element {h}, which isn't a roof that joins none")),
        };
        // Over the roof it joins, only where its top is over that one's.
        let tops: Vec<(Vec<P2>, walls::Plane)> = self
            .roof_pieces(host)?
            .into_iter()
            .flat_map(|(ring, p)| {
                let top = walls::Plane { z: p.z + self.roof_rise(host, &p), ..p };
                walls::convex_pieces(&ring).into_iter().map(move |c| (c, top))
            })
            .collect();
        Ok(faces
            .into_iter()
            .flat_map(|(edge, (loops, plane))| {
                let mine = walls::Plane { z: plane.z + self.roof_rise(r, &plane), ..plane };
                let mut kept = Vec::new();
                let mut rest = solid(&loops, &[]);
                for (piece, top) in &tops {
                    let mut out = Vec::new();
                    for part in rest {
                        let (inside, outside) = walls::split(part, piece);
                        kept.extend(
                            inside.map(|p| geom::clip(&p, |q| mine.at(q) - top.at(q))).filter(|p| p.len() >= 3 && geom::area(p) > 1.0),
                        );
                        out.extend(outside);
                    }
                    rest = out;
                }
                kept.extend(rest);
                kept.into_iter().map(move |k| (edge, (vec![k], plane)))
            })
            .collect())
    }

    /// A footprint roof's shared eave datum, including its overhang. Explicit edge pitches
    /// change the planes' gradients, not this datum; changing the default can move them vertically.
    pub fn roof_eave_height(&self, r: &Roof) -> f64 {
        self.elevation(r.level) + r.offset - r.overhang * r.slope.to_radians().tan()
    }

    pub fn roof_pitch_summary(&self, r: &Roof) -> Result<RoofPitchSummary, String> {
        if r.extrusion.is_some() {
            return Err("an extrusion roof's pitch comes from its profile".into());
        }
        if r.slope == 0.0 {
            return Ok(RoofPitchSummary { common: Some(0.0), individual: false });
        }
        let up = self.roof_uprights(r)?;
        let pitches = r.edge_slopes();
        let defining: Vec<_> = pitches.iter().enumerate().filter(|(i, _)| up.get(*i) == Some(&false)).collect();
        let common = defining.first().map(|(_, p)| **p).filter(|p| defining.iter().all(|(_, s)| (*p - **s).abs() < 1e-9));
        let individual = defining.iter().any(|(i, _)| r.slopes.get(*i).is_some_and(|p| *p > 0.0));
        Ok(RoofPitchSummary { common, individual })
    }

    /// The same candidate the inspector previews and `modify` applies. Inherit markers and
    /// upright edges keep their values; choosing all changes explicit defining pitches too.
    /// Zero keeps the existing flat-roof rule: edge pitches are retained, unused.
    pub fn roof_with_pitch(&self, r: &Roof, pitch: f64, all: bool) -> Result<Roof, String> {
        let mut next = r.clone();
        next.slope = pitch;
        if all && pitch > 0.0 {
            let up = self.roof_uprights(r)?;
            for (i, own) in next.slopes.iter_mut().enumerate() {
                if *own > 0.0 && up.get(i) == Some(&false) {
                    *own = pitch;
                }
            }
        }
        Ok(next)
    }

    /// Which edges of a roof's footprint stand upright, gable ends, numbered as `gables` numbers
    /// them: those in `gables`, and with `gable`, a rectangle's two short ends.
    pub fn roof_uprights(&self, r: &Roof) -> Result<Vec<bool>, String> {
        let n = r.edges().count();
        let mut up = vec![false; n];
        for &g in &r.gables {
            *up.get_mut(g).ok_or_else(|| format!("gable edge {g} isn't one of its {n} edges (0 to {})", n.saturating_sub(1)))? = true;
        }
        if r.gable {
            let square = |a: P2, b: P2, c: P2| (b - a).unit().dot((c - b).unit()).abs() < 1e-6;
            let ends = match geom::corners(&ccw(&r.boundary)).as_slice() {
                &[a, b, c, d] if square(a, b, c) && square(b, c, d) && square(c, d, a) => {
                    if a.dist(b) >= b.dist(c) {
                        [(b, c), (d, a)]
                    } else {
                        [(a, b), (c, d)]
                    }
                }
                _ => return Err("`gable` leaves a rectangle's ends upright; over any other footprint, name the edges in `gables`".into()),
            };
            for (u, (p, q)) in up.iter_mut().zip(geom::ring_edges(&r.boundary)) {
                *u |= ends.iter().any(|(a, b)| geom::dist_to_segment(p, *a, *b) < TOL && geom::dist_to_segment(q, *a, *b) < TOL);
            }
        }
        Ok(up)
    }

    /// The roof a plan of `level` shows over `p`, on it or on the level above: of two, the higher.
    pub fn roof_at(&self, level: impl Key, p: P2) -> Option<Id> {
        let above = self.level_above(level);
        let shown = |id: &Id| matches!(self.elements.get(id), Some(Element::Roof(r)) if self.same(r.level, level) || above.is_some_and(|a| self.same(r.level, a)));
        crate::view3d::tops_at(self, p).into_iter().filter(|(id, _)| shown(id)).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
    }

    /// The footprint edge nearest `p`, within `within` mm, of the roofs a plan of `level` shows:
    /// the roof's and the edge's numbers.
    pub fn roof_edge(&self, level: impl Key, p: P2, within: f64) -> Option<(Id, usize)> {
        self.elements
            .iter()
            .filter_map(|(&id, e)| match e {
                Element::Roof(r)
                    if r.extrusion.is_none()
                        && (self.same(r.level, level) || self.level_above(level).is_some_and(|a| self.same(r.level, a))) =>
                {
                    Some((id, r))
                }
                _ => None,
            })
            .flat_map(|(id, r)| r.edges().enumerate().map(move |(i, (a, b))| (geom::dist_to_segment(p, a, b), id, i)))
            .filter(|(d, ..)| *d <= within)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, i)| (id, i))
    }

    /// A roof's slabs: each piece's underside in space, and how far its top lies over it (at most, over a level underside).
    pub fn roof_slabs(&self, r: &Roof) -> Vec<(Vec<[f64; 3]>, f64)> {
        self.roof_prisms(r)
            .into_iter()
            .map(|(ring, bottom, top)| {
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                (bottom.lift(&ring), rise)
            })
            .collect()
    }

    /// A roof's slabs as prisms: each of its pieces (`roof_pieces`) in plan, from its underside's plane up to its top's,
    /// `roof_rise` over it; a shaped one's underside level at its base under a variable layer (`roof_under`).
    pub fn roof_prisms(&self, r: &Roof) -> Vec<(Vec<P2>, walls::Plane, walls::Plane)> {
        let under = self.roof_under(r).map(|(p, _)| p);
        self.roof_pieces(r)
            .unwrap_or_default()
            .into_iter()
            .map(|(ring, p)| {
                let top = walls::Plane { z: p.z + self.roof_rise(r, &p), ..p };
                (ring, under.unwrap_or(p), top)
            })
            .collect()
    }

    /// What a wall, a floor, a ceiling or a roof measures, worked out from its geometry, mm² and
    /// mm³: none for anything else, for a wall of no known thickness and for a roof whose faces
    /// can't be found.
    pub fn quantities(&self, id: impl Key) -> Option<Quantities> {
        let id = self.elements.id(id)?;
        match self.elements.get(id)? {
            Element::Wall(w) => self.wall_quantities(id, w),
            Element::Floor(f) => Some(self.floor_quantities(f)),
            Element::Ceiling(c) => Some(self.ceiling_quantities(c)),
            Element::Roof(r) => self.roof_quantities(r),
            _ => None,
        }
    }

    /// [`Quantities::areas`].
    pub fn areas(&self, id: impl Key) -> Option<Areas> {
        self.quantities(id).map(|q| q.areas)
    }

    /// [`Quantities::plan`].
    pub fn plan_area(&self, id: impl Key) -> Option<f64> {
        self.quantities(id).and_then(|q| q.plan)
    }

    /// [`Quantities::volume`].
    pub fn volume(&self, id: impl Key) -> Option<f64> {
        self.quantities(id).map(|q| q.volume)
    }

    /// A wall's areas and net volume: its prisms with and without its openings, their volumes over
    /// its thickness. None where the type is unknown, as no side can be measured from no thickness.
    pub(super) fn wall_quantities(&self, id: Id, w: &Wall) -> Option<Quantities> {
        let thickness = self.thickness(w);
        if thickness <= 0.0 {
            return None;
        }
        let volume = |openings| walls::prisms(self, id, openings).iter().map(walls::prism_volume).sum::<f64>();
        let (gross, net) = (volume(false), volume(true));
        Some(Quantities { areas: Areas { net: net / thickness, openings: ((gross - net) / thickness).max(0.0) }, plan: None, volume: net })
    }

    /// A floor's net areas and volume: its prisms less its shafts, by its slope, and its plan; its
    /// openings filled for what they take from it.
    pub(super) fn floor_quantities(&self, f: &Floor) -> Quantities {
        let (mut net, mut plan, mut volume) = (0.0, 0.0, 0.0);
        for (ring, bottom, top) in self.floor_prisms(f) {
            let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
            let pieces = self.less_shafts(&bottom.lift(&ring), rise).0;
            let area: f64 = pieces.iter().map(|p| geom::area(p).abs()).sum();
            plan += area;
            net += area * (1.0 + top.g.dot(top.g)).sqrt();
            volume += pieces
                .iter()
                .map(|p| {
                    let c = geom::centroid(p);
                    geom::area(p).abs() * (top.at(c) - bottom.at(c))
                })
                .sum::<f64>();
        }
        let mut whole = f.clone();
        whole.openings.clear();
        let gross: f64 =
            self.floor_prisms(&whole).into_iter().map(|(ring, _, top)| geom::area(&ring).abs() * (1.0 + top.g.dot(top.g)).sqrt()).sum();
        Quantities { areas: Areas { net, openings: (gross - net).max(0.0) }, plan: Some(plan), volume }
    }

    /// A ceiling's net area and volume: its slabs less its shafts, its thickness over that.
    pub(super) fn ceiling_quantities(&self, c: &Ceiling) -> Quantities {
        let net: f64 = self
            .ceiling_slabs(c)
            .iter()
            .map(|(face, rise)| self.less_shafts(face, *rise).0.iter().map(|p| geom::area(p).abs()).sum::<f64>())
            .sum();
        let gross = geom::area(&c.boundary).abs();
        let thickness = self.types.ceiling.get(&c.type_name).map_or(0.0, |t| t.thickness);
        Quantities { areas: Areas { net, openings: (gross - net).max(0.0) }, plan: None, volume: net * thickness }
    }

    /// A roof's net areas and volume: its prisms less its shafts, by their slopes, and its plan;
    /// its openings filled for what they take from it. None where its faces can't be found.
    pub(super) fn roof_quantities(&self, r: &Roof) -> Option<Quantities> {
        self.roof_pieces(r).ok()?;
        let (mut net, mut plan, mut volume) = (0.0, 0.0, 0.0);
        for (ring, bottom, top) in self.roof_prisms(r) {
            let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
            let pieces = self.less_shafts(&bottom.lift(&ring), rise).0;
            let area: f64 = pieces.iter().map(|p| geom::area(p).abs()).sum();
            plan += area;
            net += area * (1.0 + top.g.dot(top.g)).sqrt();
            volume += pieces
                .iter()
                .map(|p| {
                    let c = geom::centroid(p);
                    geom::area(p).abs() * (top.at(c) - bottom.at(c))
                })
                .sum::<f64>();
        }
        let mut whole = r.clone();
        whole.openings.clear();
        let gross: f64 =
            self.roof_prisms(&whole).into_iter().map(|(ring, _, top)| geom::area(&ring).abs() * (1.0 + top.g.dot(top.g)).sqrt()).sum();
        Some(Quantities { areas: Areas { net, openings: (gross - net).max(0.0) }, plan: Some(plan), volume })
    }

    /// A shaped flat roof's underside, level at its base, when its type has a variable layer, and that layer: the layers
    /// over it follow its top, those under it stay level, as a shaped floor's do (`floor_under`). None otherwise: its
    /// underside follows its top.
    pub fn roof_under(&self, r: &Roof) -> Option<(walls::Plane, Variable)> {
        if r.shape.is_empty() || r.unshapeable().is_some() {
            return None;
        }
        let v = Variable::of(self.type_layers("roof", &r.type_name))?;
        Some((walls::Plane::flat(self.elevation(r.level) + r.offset), v))
    }

    /// The variable layer element `id` keeps its underside level under: a shaped floor's (`floor_under`) or a shaped flat
    /// roof's (`roof_under`).
    pub fn variable_under(&self, id: impl Key) -> Option<Variable> {
        match self.elements.get(id) {
            Some(Element::Floor(f)) => self.floor_under(f).map(|(_, v)| v),
            Some(Element::Roof(r)) => self.roof_under(r).map(|(_, v)| v),
            _ => None,
        }
    }

    /// A shaped flat roof's slab as one closed solid, as a shaped floor's (`shape_solid`): its top's planes, its underside
    /// its thickness under them or level under a variable layer, and plumb sides. None unshaped.
    pub fn roof_solid(&self, r: &Roof) -> Option<Polyhedron> {
        if r.shape.is_empty() || r.unshapeable().is_some() {
            return None;
        }
        let f = self.roof_as_floor(r);
        let thickness = self.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness);
        self.shaped_solid(&f, &f.openings, thickness, self.roof_under(r).map(|(p, _)| p))
    }

    /// A roof's slopes less the holes in them and its openings, in convex pieces where a hole cuts one.
    pub fn roof_pieces(&self, r: &Roof) -> Result<Vec<(Vec<P2>, walls::Plane)>, String> {
        Ok(self
            .roof_faces(r)?
            .into_iter()
            .flat_map(|(loops, plane)| solid(&loops, &r.openings).into_iter().map(move |p| (p, plane)))
            .collect())
    }

    /// A floor's top: level, at its level and offset; or through there at its slope arrow's tail,
    /// rising `slope` degrees toward its head.
    pub fn floor_top(&self, f: &Floor) -> walls::Plane {
        let z = self.elevation(f.level) + f.offset;
        match f.arrow {
            Some([tail, head]) if f.slope != 0.0 && tail.dist(head) > 0.0 => {
                let g = (head - tail).unit() * f.slope.to_radians().tan();
                walls::Plane { z: z - g.dot(tail), g }
            }
            _ => walls::Plane::flat(z),
        }
    }

    /// The plane an element's sketch lies on in a model view, where Edit Boundary draws its lines in 3D: a floor's top (a
    /// sloped one's slope with it), a ceiling's underside, a roof's base, a shaft's bottom. None for anything else: a filled
    /// region is a view's, and an extruded roof is sketched in elevation.
    pub fn sketch_plane(&self, id: impl Key) -> Option<walls::Plane> {
        let p = match self.elements.get(id)? {
            Element::Floor(f) => self.floor_top(f),
            Element::Ceiling(c) => walls::Plane::flat(self.elevation(c.level) + c.offset),
            Element::Roof(r) if r.extrusion.is_none() => walls::Plane::flat(self.elevation(r.level) + r.offset),
            Element::Shaft(s) => walls::Plane::flat(self.elevation(s.level) + s.base_offset),
            _ => return None,
        };
        (p.z.is_finite() && p.g.0.is_finite() && p.g.1.is_finite()).then_some(p)
    }

    /// How far a floor's underside lies below its top, plumb: its type's thickness across its slope. A shaped floor has
    /// no slope, so it's its type's thickness plumb, and its planes meet underneath as they do on top.
    pub fn floor_depth(&self, f: &Floor) -> f64 {
        self.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness) / f.slope.to_radians().cos()
    }

    /// A shaped floor's underside, level, when its type has a variable layer: its type's thickness under where its top would
    /// be without its shape (`floor_top`, level for a shaped floor), and that layer. None otherwise: its underside follows
    /// its top.
    pub fn floor_under(&self, f: &Floor) -> Option<(walls::Plane, Variable)> {
        if f.shape.is_empty() {
            return None;
        }
        let v = Variable::of(self.type_layers("floor", &f.type_name))?;
        let top = self.floor_top(f);
        Some((walls::Plane { z: top.z - self.floor_depth(f), ..top }, v))
    }

    /// A floor's top in pieces, less its openings, each counter-clockwise with the plane it lies in: its outline over
    /// `floor_top` (in convex pieces once an opening cuts it), or a shaped floor's planes (`shape_planes`), each in convex
    /// pieces. A shape that doesn't triangulate (a file's; a command's is checked) leaves the floor as it would be without.
    pub fn floor_faces(&self, f: &Floor) -> Vec<(Vec<P2>, walls::Plane)> {
        if !f.shape.is_empty()
            && let Ok(planes) = self.shape_planes(f)
        {
            return planes.into_iter().flat_map(|(loops, plane)| solid(&loops, &[]).into_iter().map(move |r| (r, plane))).collect();
        }
        let top = self.floor_top(f);
        solid(&[ccw(&f.boundary)], &f.openings).into_iter().map(|ring| (ring, top)).collect()
    }

    /// A shaped floor's planes: its top triangulated (`shape_mesh`), and neighbouring triangles in one plane (within
    /// 0.01 mm) made one. Each plane is the loops round it, its outline counter-clockwise first and then its holes
    /// clockwise; a plane whose edges don't make such loops (it touches itself at a corner) stays its triangles.
    pub fn shape_planes(&self, f: &Floor) -> Result<Vec<Slope>, String> {
        let (t, lifted, planes) = self.shape_mesh(f, &f.openings)?;
        let at = |i: usize| lifted.get(i).copied().unwrap_or_default();
        Ok(crate::triangulation::merge(&t, &planes, &|plane: &walls::Plane, i: usize| {
            (plane.at(P2(at(i)[0], at(i)[1])) - at(i)[2]).abs() <= 0.01
        }))
    }

    /// A shaped floor's slab as one closed solid: its top's planes (`shape_planes`), under them the same planes
    /// `floor_depth` down or its level underside (`floor_under`), and plumb sides round its outline and its openings, each edge between two of the triangulation's corners. Its
    /// corners, and each face as loops of indices into them, its outline first and then its holes, counter-clockwise seen
    /// from outside. None without a shape, or for one that doesn't triangulate.
    pub fn shape_solid(&self, f: &Floor) -> Option<Polyhedron> {
        self.shape_solid_over(f, &f.openings)
    }

    /// [`shape_solid`](Self::shape_solid), open through `openings` only: none for its whole outline.
    pub fn shape_solid_over(&self, f: &Floor, openings: &[Vec<P2>]) -> Option<Polyhedron> {
        self.shaped_solid(f, openings, self.floor_depth(f), self.floor_under(f).map(|(p, _)| p))
    }

    /// A toposolid's thickness, mm: its type's, its layers' total (Revit's Default Thickness).
    pub fn toposolid_thickness(&self, t: &Toposolid) -> f64 {
        self.types.toposolid.get(&t.type_name).map_or(0.0, |x| x.thickness)
    }

    /// A toposolid's top in convex pieces, each counter-clockwise with the plane it lies in (`floor_faces` on its top).
    pub fn toposolid_faces(&self, t: &Toposolid) -> Vec<(Vec<P2>, walls::Plane)> {
        self.floor_faces(&self.toposolid_as_floor(t))
    }

    /// A toposolid's pieces in plan, each a bottom face and how far it rises to the top: what the 3D view draws as slabs.
    pub fn toposolid_slabs(&self, t: &Toposolid) -> Vec<(Vec<[f64; 3]>, f64)> {
        let thickness = self.toposolid_thickness(t);
        self.toposolid_faces(t)
            .into_iter()
            .map(|(ring, top)| {
                let bottom = walls::Plane { z: top.z - thickness, ..top };
                (bottom.lift(&ring), thickness)
            })
            .collect()
    }

    /// A toposolid's slab as one closed solid: its top's planes, and its thickness under them plumb, its sides round its
    /// boundary. None for a boundary that doesn't triangulate.
    pub fn toposolid_solid(&self, t: &Toposolid) -> Option<Polyhedron> {
        self.solid_under_shape(&self.toposolid_as_floor(t), &[], self.toposolid_thickness(t), None)
    }

    /// How much a toposolid holds, mm³.
    pub fn toposolid_volume(&self, t: &Toposolid) -> f64 {
        self.toposolid_solid(t).map_or(0.0, |p| volume(&p))
    }

    /// A toposolid's top's lowest and highest, mm.
    pub fn toposolid_range(&self, t: &Toposolid) -> (f64, f64) {
        self.toposolid_faces(t)
            .iter()
            .flat_map(|(ring, plane)| ring.iter().map(move |q| plane.at(*q)))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)))
    }

    /// A toposolid's contour lines: at each multiple of its `interval` between its top's lowest and highest (not at either),
    /// the segments where its top crosses that height. At most [`MAX_CONTOURS`] levels, and
    /// [`MAX_CONTOUR_SEGMENTS`] segments in all.
    pub fn toposolid_contours(&self, t: &Toposolid) -> Vec<(f64, Vec<(P2, P2)>)> {
        if t.interval <= 0.0 || t.shape.is_empty() {
            return Vec::new();
        }
        let (lo, hi) = self.toposolid_range(t);
        if !(lo.is_finite() && hi.is_finite()) {
            return Vec::new();
        }
        let first = (lo / t.interval).ceil() as i64;
        let last = ((hi / t.interval).floor() as i64).min(first + MAX_CONTOURS as i64 - 1);
        let f = self.toposolid_as_floor(t);
        let Ok((mesh, lifted, _)) = self.shape_mesh(&f, &[]) else { return Vec::new() };
        let mut out = Vec::new();
        let mut drawn = 0usize;
        for k in first..=last {
            let z = k as f64 * t.interval;
            let mut lines = Vec::new();
            for tri in &mesh.triangles {
                let (Some(a), Some(b), Some(c)) = (lifted.get(tri[0]), lifted.get(tri[1]), lifted.get(tri[2])) else {
                    continue;
                };
                let p = [*a, *b, *c];
                let mut hits = Vec::new();
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    let (pa, pb) = (p[a], p[b]);
                    let (da, db) = (pa[2] - z, pb[2] - z);
                    // A corner exactly at the height counts as above it: a line crosses an edge with one end below.
                    if (da < 0.0) != (db < 0.0) {
                        let s = da / (da - db);
                        hits.push(P2(pa[0] + (pb[0] - pa[0]) * s, pa[1] + (pb[1] - pa[1]) * s));
                    }
                }
                if let [a, b] = hits.as_slice()
                    && a.dist(*b) > TOL
                {
                    lines.push((*a, *b));
                    drawn += 1;
                    if drawn >= MAX_CONTOUR_SEGMENTS {
                        break;
                    }
                }
            }
            if !lines.is_empty() {
                out.push((z, lines));
            }
            if drawn >= MAX_CONTOUR_SEGMENTS {
                break;
            }
        }
        out
    }

    /// A shaped top's slab as one closed solid (`shape_solid_over`), `depth` under its top, plumb, or down to `under`.
    pub(super) fn shaped_solid(&self, f: &Floor, openings: &[Vec<P2>], depth: f64, under: Option<walls::Plane>) -> Option<Polyhedron> {
        if f.shape.is_empty() {
            return None;
        }
        self.solid_under_shape(f, openings, depth, under)
    }

    /// A shape's slab from its top's triangulation, flat or shaped (`shaped_solid` without the floor's "no shape, no
    /// solid").
    pub(super) fn solid_under_shape(&self, f: &Floor, openings: &[Vec<P2>], depth: f64, under: Option<walls::Plane>) -> Option<Polyhedron> {
        let (t, lifted, planes) = self.shape_mesh(f, openings).ok()?;
        let n = lifted.len();
        let down = |p: &[f64; 3]| [p[0], p[1], under.map_or(p[2] - depth, |u| u.at(P2(p[0], p[1])))];
        let corners: Vec<[f64; 3]> = lifted.iter().copied().chain(lifted.iter().map(down)).collect();
        let index: BTreeMap<(u64, u64), usize> = t.points.iter().enumerate().map(|(i, q)| ((q.0.to_bits(), q.1.to_bits()), i)).collect();
        let at = |i: usize| lifted.get(i).copied().unwrap_or_default();
        let pieces = crate::triangulation::merge(&t, &planes, &|plane: &walls::Plane, i: usize| {
            (plane.at(P2(at(i)[0], at(i)[1])) - at(i)[2]).abs() <= 0.01
        });
        let mut faces = Vec::new();
        for (loops, _) in pieces {
            let top: Option<Vec<Vec<usize>>> =
                loops.iter().map(|l| l.iter().map(|q| index.get(&(q.0.to_bits(), q.1.to_bits())).copied()).collect()).collect();
            let top = top?;
            let bottom = top.iter().map(|l| l.iter().rev().map(|i| i + n).collect()).collect();
            faces.push(top);
            faces.push(bottom);
        }
        // An edge only one triangle runs along, counter-clockwise round it, is on the outline or an opening's: a side there.
        let sides: BTreeSet<(usize, usize)> = t.triangles.iter().flat_map(|k| [(k[0], k[1]), (k[1], k[2]), (k[2], k[0])]).collect();
        let edges = sides.iter().filter(|(a, b)| !sides.contains(&(*b, *a)));
        faces.extend(edges.map(|&(a, b)| vec![vec![a + n, b + n, b, a]]));
        Some((corners, faces))
    }

    /// A shaped floor's top over its whole outline, its openings as if closed, as triangles in plan with their planes:
    /// what a wall attached to it follows, as a slope arrow's plane runs on over an opening. None for a shape that doesn't
    /// triangulate.
    pub fn shape_triangles(&self, f: &Floor) -> Vec<(Vec<P2>, walls::Plane)> {
        let Ok((t, _, planes)) = self.shape_mesh(f, &[]) else { return Vec::new() };
        let corner = |i: usize| t.points.get(i).copied().unwrap_or_default();
        t.triangles.iter().zip(planes).map(|(k, plane)| (k.map(corner).to_vec(), plane)).collect()
    }

    /// A shaped floor's top triangulated (`triangulation::constrained`: its outline and `openings`, its points as corners
    /// and its split lines as edges), each corner lifted to `floor_top` plus the height of the point there (within `TOL`; a
    /// corner with none, 0), and each triangle's plane.
    pub(super) fn shape_mesh(&self, f: &Floor, openings: &[Vec<P2>]) -> Result<ShapeMesh, String> {
        let points: Vec<P2> = f.shape.points.iter().map(|p| p.at).collect();
        let lines: Vec<(P2, P2)> = f.shape.lines.iter().map(|l| (l.a, l.b)).collect();
        let t = crate::triangulation::constrained(&f.boundary, openings, &points, &lines)?;
        let top = self.floor_top(f);
        let height = |q: P2| {
            f.shape.points.iter().filter(|p| p.at.dist(q) <= TOL).min_by(|a, b| a.at.dist(q).total_cmp(&b.at.dist(q))).map_or(0.0, |p| p.z)
        };
        let lifted: Vec<[f64; 3]> = t.points.iter().map(|&q| [q.0, q.1, top.at(q) + height(q)]).collect();
        let at = |i: usize| lifted.get(i).copied().unwrap_or_default();
        let planes: Vec<walls::Plane> =
            t.triangles.iter().map(|k| walls::Plane::of(&k.map(at)).unwrap_or_else(|| walls::Plane::flat(at(k[0])[2]))).collect();
        Ok((t, lifted, planes))
    }

    /// A shaped floor's creases: each edge of its top's planes (`shape_planes`) once, its ends where the top is, the outline's
    /// edges among them. What a drag of its shape previews, given the floor with the shape it would have. None without a
    /// shape, or for one that doesn't triangulate.
    pub fn shape_creases(&self, f: &Floor) -> Vec<[[f64; 3]; 2]> {
        if f.shape.is_empty() {
            return Vec::new();
        }
        let key = |p: [f64; 3]| [p[0], p[1], p[2]].map(|v| (v * 100.0).round() as i64);
        let mut seen = BTreeSet::new();
        let mut creases = Vec::new();
        for (loops, plane) in self.shape_planes(f).unwrap_or_default() {
            for ring in &loops {
                for (a, b) in geom::ring_edges(ring) {
                    let (a, b) = ([a.0, a.1, plane.at(a)], [b.0, b.1, plane.at(b)]);
                    let k = if key(a) <= key(b) { (key(a), key(b)) } else { (key(b), key(a)) };
                    if seen.insert(k) {
                        creases.push([a, b]);
                    }
                }
            }
        }
        creases
    }

    /// A shaped floor's folding lines, as Revit calls them: the creases between its planes (`shape_creases`) that no split
    /// line makes and that aren't its outline's or an opening's edges, in plan. What Convert Lines makes split lines.
    pub fn shape_folds(&self, f: &Floor) -> Vec<(P2, P2)> {
        let rings: Vec<(P2, P2)> = std::iter::once(&f.boundary).chain(&f.openings).flat_map(|r| geom::ring_edges(r)).collect();
        let lines: Vec<(P2, P2)> = f.shape.lines.iter().map(|l| (l.a, l.b)).collect();
        let on = |segs: &[(P2, P2)], q: P2| segs.iter().any(|&(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
        self.shape_creases(f)
            .into_iter()
            .map(|[a, b]| (P2(a[0], a[1]), P2(b[0], b[1])))
            .filter(|&(a, b)| !on(&rings, (a + b) * 0.5) && !on(&lines, (a + b) * 0.5))
            .collect()
    }

    /// How far a floor's top lies above where it would be without its shape at `q`, mm: by the piece of its top over `q`,
    /// or within `TOL` of one's edge; 0 off it, or without a shape.
    pub fn shape_height(&self, f: &Floor, q: P2) -> f64 {
        if f.shape.is_empty() {
            return 0.0;
        }
        let top = self.floor_top(f);
        let near = |r: &[P2]| geom::contains(r, q) || geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
        self.floor_faces(f).iter().find(|(r, _)| near(r)).map_or(0.0, |(_, plane)| plane.at(q) - top.at(q))
    }

    /// A shaped floor's points with the heights shape editing labels them with in plan: each above (negative, below) the
    /// top as it would be without the shape, or with `absolute`, above the floor's level, as the Options Bar's Elevation
    /// reads.
    pub fn shape_labels(&self, f: &Floor, absolute: bool) -> Vec<(P2, f64)> {
        let top = self.floor_top(f);
        let level = self.elevation(f.level);
        f.shape.points.iter().map(|p| (p.at, if absolute { p.z + top.at(p.at) - level } else { p.z })).collect()
    }

    /// A floor's slabs: its underside less its openings (in convex pieces once one cuts it), each a
    /// flat polygon in space, counter-clockwise; and how far its top lies above that.
    pub fn floor_slabs(&self, f: &Floor) -> Vec<(Vec<[f64; 3]>, f64)> {
        self.floor_prisms(f)
            .into_iter()
            .map(|(ring, bottom, top)| {
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                (bottom.lift(&ring), rise)
            })
            .collect()
    }

    /// A floor's slabs as prisms: each piece of its top (`floor_faces`) in plan, from its underside's plane up to its
    /// top's. The underside is the top `floor_depth` down, or level under a variable layer (`floor_under`).
    pub fn floor_prisms(&self, f: &Floor) -> Vec<(Vec<P2>, walls::Plane, walls::Plane)> {
        let depth = self.floor_depth(f);
        let under = self.floor_under(f).map(|(p, _)| p);
        self.floor_faces(f).into_iter().map(|(ring, top)| (ring, under.unwrap_or(walls::Plane { z: top.z - depth, ..top }), top)).collect()
    }

    /// How much a floor holds, mm³: each of its prisms (`floor_prisms`), less the shafts through it, its plan through how
    /// far its top lies over its underside at its middle, as both are planes.
    pub fn floor_volume(&self, f: &Floor) -> f64 {
        self.floor_prisms(f)
            .into_iter()
            .map(|(ring, bottom, top)| {
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                self.less_shafts(&bottom.lift(&ring), rise)
                    .0
                    .iter()
                    .map(|piece| {
                        let (a, c) = (geom::area(piece).abs(), geom::centroid(piece));
                        a * (top.at(c) - bottom.at(c))
                    })
                    .sum::<f64>()
            })
            .sum()
    }

    /// A ceiling's slabs: its underside less its openings (in convex pieces once one cuts it), each
    /// counter-clockwise; and its thickness.
    pub fn ceiling_slabs(&self, c: &Ceiling) -> Vec<(Vec<[f64; 3]>, f64)> {
        let under = walls::Plane::flat(self.elevation(c.level) + c.offset);
        let t = self.types.ceiling.get(&c.type_name).map_or(0.0, |t| t.thickness);
        solid(&[ccw(&c.boundary)], &c.openings).into_iter().map(|ring| (under.lift(&ring), t)).collect()
    }

    /// A floor's, a ceiling's or a roof's slab: `face`, a flat polygon in space, counter-clockwise,
    /// and what lies up to `rise` over it. In plan, what's left of it where shafts pass through it,
    /// and those shafts: a shaft cuts what its span reaches into over its outline, all the way
    /// through.
    pub fn less_shafts(&self, face: &[[f64; 3]], rise: f64) -> (Vec<Vec<P2>>, Vec<Id>) {
        let ring: Vec<P2> = face.iter().map(|p| P2(p[0], p[1])).collect();
        let Some(plane) = walls::Plane::of(face) else { return (vec![ring], Vec::new()) };
        let area = |rings: &[Vec<P2>]| rings.iter().map(|r| geom::area(r).abs()).sum::<f64>();
        let reach = ring.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |[x0, y0, x1, y1], q| {
            [x0.min(q.0), y0.min(q.1), x1.max(q.0), y1.max(q.1)]
        });
        let (mut pieces, mut cut) = (vec![ring], Vec::new());
        // Each shaft's span and plan box once a model: a slab's cost is the shafts that may reach it, not the project's.
        let shafts = self.derived.shafts(&self.elements, || self.shaft_table());
        for sh in shafts.iter() {
            // All of it to one side in plan takes nothing off.
            if sh.plan[2] < reach[0] || sh.plan[0] > reach[2] || sh.plan[3] < reach[1] || sh.plan[1] > reach[3] {
                continue;
            }
            let zs = sh.boundary.iter().map(|q| plane.at(*q));
            let (lo, hi) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
            if !(lo < sh.top - TOL && hi + rise > sh.bottom + TOL) {
                continue;
            }
            let Some(Element::Shaft(s)) = self.elements.get(sh.id) else { continue };
            let cut_rings = Self::shaft_cut_rings(s);
            let before = area(&pieces);
            for ring in &cut_rings {
                pieces = walls::minus(&pieces, ring);
            }
            if area(&pieces) < before - 1.0 {
                cut.push(sh.id);
            }
        }
        // Its twin, which tests hold it to: every shaft asked of the geometry.
        #[cfg(test)]
        {
            let (mut all, mut through) = (vec![face.iter().map(|p| P2(p[0], p[1])).collect::<Vec<P2>>()], Vec::new());
            for id in self.rare("shaft") {
                let Some(Element::Shaft(sh)) = self.elements.get(id) else { continue };
                let (bottom, top) = self.span(sh.level, sh.base_offset, sh.top_level, sh.height);
                let zs = sh.boundary.iter().map(|q| plane.at(*q));
                let (lo, hi) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
                if !(lo < top - TOL && hi + rise > bottom + TOL) {
                    continue;
                }
                let Some(Element::Shaft(s)) = self.elements.get(id) else { continue };
                let cut_rings = Self::shaft_cut_rings(s);
                let before = area(&all);
                for ring in &cut_rings {
                    all = walls::minus(&all, ring);
                }
                if area(&all) < before - 1.0 {
                    through.push(id);
                }
            }
            assert_eq!((&pieces, &cut), (&all, &through), "a slab less the shafts found by their boxes");
        }
        (pieces, cut)
    }

    /// The rings a shaft actually cuts: its outline less its openings, as simple rings (`walls::minus` splits the outline
    /// round each hole).
    pub(super) fn shaft_cut_rings(sh: &Shaft) -> Vec<Vec<P2>> {
        let mut rings = vec![sh.boundary.clone()];
        for hole in &sh.openings {
            if rings.is_empty() {
                break;
            }
            rings = walls::minus(&rings, hole);
        }
        rings
    }

    /// Every shaft's span and plan box, as [`Model::less_shafts`] asks of them, by id.
    pub(crate) fn shaft_table(&self) -> Vec<crate::derived::ShaftReach> {
        let mut table = Vec::new();
        for id in self.rare("shaft") {
            let Some(Element::Shaft(sh)) = self.elements.get(id) else { continue };
            let (bottom, top) = self.span(sh.level, sh.base_offset, sh.top_level, sh.height);
            let plan =
                sh.boundary.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |[x0, y0, x1, y1], q| {
                    [x0.min(q.0), y0.min(q.1), x1.max(q.0), y1.max(q.1)]
                });
            table.push(crate::derived::ShaftReach { id, bottom, top, plan, boundary: sh.boundary.clone() });
        }
        table
    }

    /// The type of a column, a structural column or a footing.
    pub fn column_type(&self, e: &Element) -> Option<&ColumnType> {
        let (col, types) = match e {
            Element::Column(c) => (c, &self.types.column),
            Element::StructuralColumn(c) => (c, &self.types.structural_column),
            Element::Footing(c) => (c, &self.types.footing),
            _ => return None,
        };
        types.get(&col.type_name)
    }

    /// The type of a beam or another run.
    pub fn run_type(&self, e: &Element) -> Option<&RunType> {
        self.types.runs.get(e.category())?.get(&e.run()?.type_name)
    }

    /// A run worked out: its ends and its section. None for another element, or a type it doesn't have.
    pub fn run_geom(&self, e: &Element) -> Option<crate::runs::Geom> {
        Some(crate::runs::Geom::of(self, e.run()?, self.run_type(e)?))
    }

    /// A column's outline in plan (a structural column's, a footing's): its rectangle turned to its angle, or a round one's
    /// 24-sided polygon, or a steel section's outer edge. Nothing for another element, or an unknown type.
    pub fn column_outline(&self, e: &Element) -> Vec<P2> {
        let (Some(col), Some(t)) = (e.column(), self.column_type(e)) else { return Vec::new() };
        if let Some(p) = &t.profile {
            return p.rings(t.width, t.depth).into_iter().next().map(|r| self.column_placed(col, &r)).unwrap_or_default();
        }
        if t.round {
            return (0..24).map(|i| col.at + heading(f64::from(i) * 15.0) * (t.width / 2.0)).collect();
        }
        let (u, w, d) = (heading(col.angle), t.width / 2.0, t.depth / 2.0);
        [(-w, -d), (w, -d), (w, d), (-w, d)].into_iter().map(|(a, c)| col.at + u * a + u.perp() * c).collect()
    }

    /// A steel column's hole in plan (a tube's, a pipe's): none for another.
    pub fn column_holes(&self, e: &Element) -> Vec<Vec<P2>> {
        let (Some(col), Some(t)) = (e.column(), self.column_type(e)) else { return Vec::new() };
        let Some(p) = &t.profile else { return Vec::new() };
        p.rings(t.width, t.depth).iter().skip(1).map(|r| self.column_placed(col, r)).collect()
    }

    /// What a column's solid is made of in plan, each piece a prism up its height: its outline, or a hollow section's pieces
    /// round its hole.
    pub fn column_pieces(&self, e: &Element) -> Vec<Vec<P2>> {
        let (Some(col), Some(t)) = (e.column(), self.column_type(e)) else { return Vec::new() };
        match &t.profile {
            Some(p) if p.hollow() => p.pieces(t.width, t.depth).iter().map(|q| self.column_placed(col, &q.ring())).collect(),
            _ => vec![self.column_outline(e)],
        }
    }

    /// A column's section's points, x along its angle and y square to it, placed round where it stands.
    pub(super) fn column_placed(&self, col: &Column, pts: &[P2]) -> Vec<P2> {
        let u = heading(col.angle);
        pts.iter().map(|q| col.at + u * q.0 + u.perp() * q.1).collect()
    }

    /// Sheet `id`.
    pub fn sheet(&self, id: impl Key) -> Option<&Sheet> {
        match self.elements.get(id) {
            Some(Element::Sheet(s)) => Some(s),
            _ => None,
        }
    }

    /// The box 3D view `view` is cut to, its min and max corners: none when it has none, or it's turned off.
    pub fn section_box(&self, view: impl Key) -> Option<([f64; 3], [f64; 3])> {
        match self.elements.get(view) {
            Some(Element::View3D(View3D { section_box: Some(b), .. })) if b.on => Some((b.min, b.max)),
            _ => None,
        }
    }

    /// What 3D view `view` sketches on: its own work plane, else the lowest level's (none in a project without levels).
    pub fn work_plane(&self, view: Option<Id>) -> crate::workplane::WorkPlane {
        let own = view.and_then(|v| match self.elements.get(v) {
            Some(Element::View3D(v3)) => v3.work_plane.clone(),
            _ => None,
        });
        own.unwrap_or_else(|| {
            let lowest = self.levels().first().map(|(id, _)| self.guid(*id));
            crate::workplane::WorkPlane { level: lowest, ..Default::default() }
        })
    }

    /// The default 3D view, `{3D}`: the 3D view of that name, once something has made it.
    pub fn default_3d(&self) -> Option<Id> {
        // A rare kind, kept by the lookup: the Properties palette asks every frame, and walking a tower's elements cost a frame.
        self.lookup().rare("view3d").find(|id| matches!(self.elements.get(*id), Some(Element::View3D(v)) if v.name == "{3D}"))
    }

    /// The level a point at height `z` stands on: the highest level at or below it, else the lowest. A camera stands on the
    /// plan of that level.
    pub fn camera_level(&self, z: f64) -> Option<Id> {
        let levels = self.levels();
        levels.iter().rev().find(|(_, l)| l.elevation <= z + TOL).or_else(|| levels.first()).map(|(id, _)| *id)
    }

    /// The name of view `id`: a level's plan, a section, an elevation, a schedule or a 3D view;
    /// none for another element.
    pub fn view_name(&self, id: impl Key) -> Option<&str> {
        match self.elements.get(id) {
            Some(Element::Level(l)) => Some(&l.name),
            Some(Element::Section(v) | Element::Elevation(v)) => Some(&v.name),
            Some(Element::Schedule(sc)) => Some(&sc.name),
            Some(Element::PanelSchedule(ps)) => Some(&ps.name),
            Some(Element::RebarDetail(rd)) => Some(&rd.name),
            Some(Element::View3D(v)) => Some(&v.name),
            Some(Element::PlanView(v)) => Some(&v.name),
            Some(Element::DetailView(v)) => Some(&v.name),
            _ => None,
        }
    }

    /// The views, by id: the levels' plans, the plan views, sections, elevations, detail views, schedules and 3D views. From
    /// the lookup.
    pub fn views(&self) -> BTreeSet<Id> {
        let lookup = self.lookup();
        let mut ids: BTreeSet<Id> = lookup.levels().collect();
        for cat in ["planview", "section", "elevation", "detail", "schedule", "panelschedule", "rebardetail", "view3d"] {
            ids.extend(lookup.rare(cat));
        }
        ids
    }

    /// The view named `name` (the first, by id, were two so named).
    pub fn view_named(&self, name: &str) -> Option<Id> {
        self.views().into_iter().find(|id| self.view_name(*id) == Some(name))
    }

    /// The sheets, by id.
    pub fn sheets(&self) -> Vec<Id> {
        self.lookup().rare("sheet").collect()
    }

    /// The sheet numbered `n`, or else named `n` (the first, by id).
    pub fn sheet_numbered(&self, n: &str) -> Option<Id> {
        self.sheets().into_iter().find(|id| self.sheet(*id).is_some_and(|sh| sh.number == n || sh.name == n))
    }

    /// What is on sheet `sheet`, by id: its viewports, and the notes, lines, regions and details drawn on it.
    pub fn on_sheet(&self, sheet: impl Key) -> Vec<Id> {
        let g = self.guid(sheet);
        let ids: Vec<Id> = self.lookup().referrers(&g).collect();
        #[cfg(test)]
        {
            let every: Vec<Id> = self.elements.iter().filter(|(_, e)| e.refs().contains(&g)).map(|(id, _)| *id).collect();
            assert_eq!(ids, every, "what is on sheet {g}");
        }
        ids
    }

    /// Section or elevation `id`.
    pub fn section(&self, id: impl Key) -> Option<&Section> {
        match self.elements.get(id) {
            Some(Element::Section(v) | Element::Elevation(v)) => Some(v),
            _ => None,
        }
    }

    /// Section or elevation `id`, or the section a detail view of one shows: its region cut from its parent's line, with
    /// the detail's own name and graphics. None for another view.
    pub fn section_geometry(&self, id: impl Key) -> Option<Section> {
        match self.elements.get(id)? {
            Element::Section(v) | Element::Elevation(v) => Some(v.clone()),
            Element::DetailView(d) => {
                let parent = match self.elements.get(d.parent)? {
                    Element::Section(v) | Element::Elevation(v) => v,
                    _ => return None,
                };
                let u = (parent.end - parent.start).unit();
                let [lo, hi] = d.region;
                let mut s = parent.clone();
                s.name = d.name.clone();
                s.start = parent.start + u * lo.0;
                s.end = parent.start + u * hi.0;
                s.crop = Some([lo.1, hi.1]);
                s.mark = None;
                s.reference = parent.reference;
                s.graphics = d.graphics.clone();
                s.underlay = None;
                Some(s)
            }
            _ => None,
        }
    }

    /// The first of `base`, `base 2`, `base 3`… (or with `numbered`, `base 1`, `base 2`…) that no
    /// view has.
    pub fn free_view_name(&self, base: &str, numbered: bool) -> String {
        // The views from the lookup, rather than every element asked whether it is one.
        let taken: BTreeSet<&str> = self.views().into_iter().filter_map(|id| self.view_name(id)).collect();
        // Its twin, which tests hold it to: every element asked.
        #[cfg(test)]
        assert_eq!(taken, self.elements.keys().filter_map(|id| self.view_name(*id)).collect::<BTreeSet<&str>>());
        (1..)
            .map(|n| if n == 1 && !numbered { base.to_string() } else { format!("{base} {n}") })
            .find(|n| !taken.contains(n.as_str()))
            .unwrap_or_default()
    }

    /// The box around the walls (faces included) and floors in plan.
    pub fn footprint(&self) -> Option<(P2, P2)> {
        use rayon::prelude::*;
        // Each wall joined on its own, on every core: a tower's elevation joined a hundred thousand walls one by one.
        let all: Vec<(Id, &Element)> = self.elements.iter().map(|(id, e)| (*id, e)).collect();
        let grow = |b: Option<(P2, P2)>, p: P2| {
            Some(b.map_or((p, p), |(lo, hi)| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))))
        };
        let join = |a: Option<(P2, P2)>, b: Option<(P2, P2)>| match (a, b) {
            (Some((lo, hi)), Some(o)) => grow(grow(Some(o), lo), hi),
            (a, b) => a.or(b),
        };
        all.par_chunks(1024)
            .map(|chunk| {
                chunk
                    .iter()
                    .flat_map(|&(id, e)| match e {
                        Element::Wall(_) => walls::outline(self, id),
                        Element::Floor(f) => f.boundary.clone(),
                        _ => Vec::new(),
                    })
                    .fold(None, grow)
            })
            .reduce(|| None, join)
    }

    /// The side of the building `at` is on: the way it lies farther from the building's middle.
    pub fn facing_from(&self, at: P2) -> Option<Facing> {
        let (lo, hi) = self.footprint()?;
        let d = at - (lo + hi) * 0.5;
        Some(match (d.0.abs() > d.1.abs(), d.0 > 0.0, d.1 > 0.0) {
            (true, true, _) => Facing::East,
            (true, false, _) => Facing::West,
            (false, _, true) => Facing::North,
            (false, _, false) => Facing::South,
        })
    }

    /// The line of an elevation of the building's `facing` side: 3 m out from it, or through
    /// `through`, and 1 m past it each way; it looks back at the building.
    pub fn elevation_line(&self, facing: Facing, through: Option<P2>) -> Option<(P2, P2)> {
        let (lo, hi) = self.footprint()?;
        let (middle, out) = ((lo + hi) * 0.5, facing.out());
        let u = out.perp();
        let reach = through.map_or((hi - lo).dot(out).abs() / 2.0 + 3000.0, |p| (p - middle).dot(out));
        let half = (hi - lo).dot(u).abs() / 2.0 + 1000.0;
        let base = middle + out * reach;
        Some((base - u * half, base + u * half))
    }

    /// Where a tag points at element `id`: a door's or window's centre, on its wall's centre line; the middle of a wall's or a run's
    /// centre line; a column's, a component's or a room's point; a floor's, ceiling's or roof's outline's centre; a stair's or
    /// ramp's start. None for what has no place in a plan to point at.
    pub fn anchor(&self, id: impl Key) -> Option<P2> {
        let middle = |a: P2, b: P2| Some((a + b) * 0.5);
        match self.elements.get(id)? {
            Element::Door(o) | Element::Window(o) => self.wall(o.host).map(|w| walls::Axis::of(w).at(o.offset, 0.0)),
            Element::Wall(w) => {
                let axis = walls::Axis::of(w);
                Some(axis.at(axis.length() / 2.0, 0.0))
            }
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => Some(c.at),
            Element::Component(c) => Some(c.at),
            Element::Room(r) => Some(r.point),
            Element::NorthArrow(n) => Some(n.at),
            Element::PropertyLine(pl) => Some(geom::centroid(&pl.points)),
            run_arm!(r) => middle(r.start, r.end),
            Element::Stair(s) => Some(s.start),
            Element::Ramp(r) => Some(r.start),
            Element::Floor(Floor { boundary, .. }) | Element::Ceiling(Ceiling { boundary, .. }) | Element::Roof(Roof { boundary, .. }) => {
                (!boundary.is_empty()).then(|| boundary.iter().fold(P2(0.0, 0.0), |sum, p| sum + *p) * (1.0 / boundary.len() as f64))
            }
            _ => None,
        }
    }
}
