#[allow(unused_imports)]
use super::*;

impl Model {
    /// What technical standard (NBR, ISO, ANSI, EU, JIS) drawing conventions follow: the project's own, else ISO. A project made
    /// before standards existed has none, and its sheets are not changed by guessing one from its language or units.
    ///
    /// A standard of the project's reports the built-in one it was based on; its own values are in
    /// [`Model::standard_definition`].
    pub fn standard(&self) -> crate::standards::TechnicalStandard {
        use crate::standards::{StandardRef, TechnicalStandard};
        let mut reference = self.standard.clone();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(StandardRef::Custom(name)) = reference {
            if !seen.insert(name.clone()) {
                return TechnicalStandard::Iso;
            }
            let Some(definition) = self.standards.get(&name) else { return TechnicalStandard::Iso };
            match &definition.base {
                Some(base) => {
                    if let Some(std) = base.builtin {
                        return std;
                    }
                    reference = base.custom.clone().map(StandardRef::Custom);
                }
                None => return TechnicalStandard::Iso,
            }
        }
        match reference {
            Some(StandardRef::Builtin(std)) => std,
            _ => TechnicalStandard::Iso,
        }
    }

    /// The complete definition of the standard the project follows: a built-in one from its cache, one of the project's, else
    /// ISO.
    pub fn standard_definition(&self) -> std::borrow::Cow<'_, crate::standards::StandardDefinition> {
        use crate::standards::StandardRef;
        match &self.standard {
            Some(StandardRef::Builtin(std)) => std::borrow::Cow::Borrowed(std.definition()),
            Some(StandardRef::Custom(name)) => match self.standards.get(name) {
                Some(definition) => std::borrow::Cow::Borrowed(definition),
                None => std::borrow::Cow::Borrowed(crate::standards::TechnicalStandard::Iso.definition()),
            },
            None => std::borrow::Cow::Borrowed(crate::standards::TechnicalStandard::Iso.definition()),
        }
    }

    /// The code of the built-in standard the project follows, or the name of its own; none when it follows none.
    pub fn standard_code(&self) -> Option<&str> {
        match &self.standard {
            Some(crate::standards::StandardRef::Builtin(std)) => Some(std.code()),
            Some(crate::standards::StandardRef::Custom(name)) => Some(name),
            None => None,
        }
    }

    /// Whether the project follows a built-in standard, whose pens, styles, sheets and types are read-only here.
    pub fn standard_locked(&self) -> bool {
        matches!(self.standard, Some(crate::standards::StandardRef::Builtin(_)))
    }

    /// The project's own standard it follows, if any, to be edited.
    pub fn custom_standard_mut(&mut self) -> Option<&mut crate::standards::StandardDefinition> {
        let crate::standards::StandardRef::Custom(name) = self.standard.as_ref()? else { return None };
        let name = name.clone();
        self.standards.get_mut(&name)
    }

    /// The margins and title block the standard the project follows gives sheet `size`.
    pub fn standard_margins(&self, size: &str) -> crate::standards::SheetMargins {
        let definition = self.standard_definition();
        let size = crate::model::paper_name(size);
        let margins = |wanted: &str| {
            let wanted_paper = crate::model::paper(wanted);
            definition
                .sheets
                .iter()
                .find(|(key, _)| {
                    crate::model::paper_name(key) == wanted || (wanted_paper.is_some() && crate::model::paper(key) == wanted_paper)
                })
                .map(|(_, margins)| *margins)
        };
        margins(&size).or_else(|| margins("A3")).unwrap_or_else(|| crate::standards::TechnicalStandard::Iso.sheet_margins(&size))
    }

    /// The name of the level type the standard adopts: its `Level Head`, else the first it owns.
    pub fn adopted_level_type_name(&self) -> Option<String> {
        self.standard_definition().adopted_level_head().map(|(name, _)| name.clone())
    }

    /// The name of the spot elevation type the standard adopts: its `Spot Elevation`, else the first it owns.
    pub fn adopted_spot_type_name(&self) -> Option<String> {
        self.standard_definition().adopted_spot_elevation().map(|(name, _)| name.clone())
    }

    /// The name of the section type the standard adopts: its `Section`, else the first it owns.
    pub fn adopted_section_type_name(&self) -> Option<String> {
        self.standard_definition().adopted_section_type().map(|(name, _)| name.clone())
    }

    /// The name of the elevation type the standard adopts: its `Elevation`, else the first it owns.
    pub fn adopted_elevation_type_name(&self) -> Option<String> {
        self.standard_definition().adopted_elevation_type().map(|(name, _)| name.clone())
    }

    /// The name of the text type the standard adopts, for annotations and dimensions.
    pub fn adopted_text_type_name(&self) -> Option<String> {
        self.standard_definition().adopted_text_type().map(|(name, _)| name.clone())
    }

    /// Why a label of type `actual` can't stand here, when the project adopts its standard's annotation types.
    pub fn adopted_annotation_error(&self, who: &str, what: &str, actual: &str, wanted: &str) -> String {
        format!(
            "{who} is of {what} `{actual}`; the project adopts the type of the technical standard `{}` (`{wanted}`): give it \
             `{wanted}`, change the standard, or turn Adopt Dimensions & Annotations off with \
             `standard {{\"adopt_dimension_types\": false}}`",
            self.standard().short_name()
        )
    }

    /// The name of the dimension type the standard the project follows owns.
    pub fn standard_dimension_type_name(&self) -> String {
        self.standard_definition().standard_dimension().0
    }

    /// The dimension type a new dimension of `kind` takes: the standard's own when the project adopts it, else the project's
    /// usual first type for that kind.
    pub fn dimension_type_for_new(&self, kind: crate::model::DimKind) -> String {
        if self.adopt_dimension_types {
            self.standard_dimension_type_name()
        } else {
            crate::dims::default_type(&self.dimension_types, kind).cloned().unwrap_or_default()
        }
    }

    /// Why a dimension of type `actual` can't stand here, when the project adopts its standard's dimension type.
    pub fn adopted_dimension_error(&self, who: &str, actual: &str) -> String {
        let wanted = self.standard_dimension_type_name();
        format!(
            "{who} is of dimension type `{actual}`; the project adopts the dimension type of the technical standard `{}` (`{wanted}`): \
             give it `{wanted}`, change the standard, or turn Adopt Dimensions & Annotations off with \
             `standard {{\"adopt_dimension_types\": false}}`",
            self.standard().short_name()
        )
    }

    /// Where the project's values differ from those of the standard it follows. Categories and types the standard doesn't name
    /// are not compared.
    pub fn standard_differs(&self) -> crate::standards::StandardDiffers {
        // A family's parts take ids and GUIDs when the library syncs them; they are not a difference of its drawing.
        fn same_family(a: &crate::family::Family, b: &crate::family::Family) -> bool {
            fn strip(value: &mut serde_json::Value) {
                match value {
                    serde_json::Value::Object(map) => {
                        map.remove("id");
                        map.remove("guid");
                        for value in map.values_mut() {
                            strip(value);
                        }
                    }
                    serde_json::Value::Array(items) => {
                        for item in items {
                            strip(item);
                        }
                    }
                    _ => {}
                }
            }
            let mut a = serde_json::to_value(a).unwrap_or_default();
            let mut b = serde_json::to_value(b).unwrap_or_default();
            strip(&mut a);
            strip(&mut b);
            a == b
        }
        let definition = self.standard_definition();
        let line_weights = self.line_weights().as_ref() != &definition.line_weights;
        let object_styles = definition.object_styles.iter().any(|(category, style)| self.object_style(category) != *style);
        let annotation_types = definition.level_heads.iter().any(|(name, t)| self.level_types.get(name) != Some(t))
            || definition.spot_elevations.iter().any(|(name, t)| self.spot_elevation_types.get(name) != Some(t));
        let section_types = definition.section_types.iter().any(|(name, t)| self.section_types.get(name) != Some(t));
        let elevation_types = definition.elevation_types.iter().any(|(name, t)| self.elevation_types.get(name) != Some(t));
        let text_types = definition.text_types.iter().any(|(name, t)| self.text_types.get(name) != Some(t));
        let annotation_families =
            definition.annotation_families.iter().any(|(name, f)| self.families.get(name).is_none_or(|mine| !same_family(mine, f)));
        crate::standards::StandardDiffers {
            line_weights,
            object_styles,
            annotation_types,
            section_types,
            elevation_types,
            text_types,
            annotation_families,
        }
    }

    /// Its line weights changed: a standard of the project's keeps them too, so switching away and back restores them.
    pub fn standard_line_weights_changed(&mut self) {
        let line_weights = self.line_weights().into_owned();
        if let Some(definition) = self.custom_standard_mut() {
            definition.line_weights = line_weights;
        }
    }

    /// Its object style of `category` changed, or went back to what a project starts with: a standard of the project's keeps
    /// the categories it owns; a category outside its definition stays the project's.
    pub fn standard_object_style_changed(&mut self, category: &str, style: Option<crate::styles::ObjectStyle>) {
        let owned = self.custom_standard_mut().is_some_and(|definition| definition.object_styles.contains_key(category));
        if !owned {
            return;
        }
        if let Some(definition) = self.custom_standard_mut() {
            match style {
                Some(style) => definition.object_styles.insert(category.to_string(), style),
                None => definition.object_styles.remove(category),
            };
        }
    }

    /// Its object styles went back to what a project starts with: a standard of the project's owns none now.
    pub fn standard_object_styles_reset(&mut self) {
        if let Some(definition) = self.custom_standard_mut() {
            definition.object_styles.clear();
        }
    }

    /// Its level type `name` changed, or went, as a standard of the project's keeps it.
    pub fn standard_level_type_changed(&mut self, name: &str, value: Option<&crate::elevation_types::LevelType>) {
        let Some(definition) = self.custom_standard_mut() else { return };
        match value {
            Some(value) => definition.level_heads.insert(name.to_string(), value.clone()),
            None => definition.level_heads.remove(name),
        };
    }

    /// Its spot elevation type `name` changed, or went, as a standard of the project's keeps it.
    pub fn standard_spot_type_changed(&mut self, name: &str, value: Option<&crate::elevation_types::SpotElevationType>) {
        let Some(definition) = self.custom_standard_mut() else { return };
        match value {
            Some(value) => definition.spot_elevations.insert(name.to_string(), value.clone()),
            None => definition.spot_elevations.remove(name),
        };
    }

    /// Its section type `name` changed, or went, as a standard of the project's keeps it.
    pub fn standard_section_type_changed(&mut self, name: &str, value: Option<&crate::headings::SectionType>) {
        let Some(definition) = self.custom_standard_mut() else { return };
        match value {
            Some(value) => definition.section_types.insert(name.to_string(), value.clone()),
            None => definition.section_types.remove(name),
        };
    }

    /// Its elevation type `name` changed, or went, as a standard of the project's keeps it.
    pub fn standard_elevation_type_changed(&mut self, name: &str, value: Option<&crate::headings::ElevationType>) {
        let Some(definition) = self.custom_standard_mut() else { return };
        match value {
            Some(value) => definition.elevation_types.insert(name.to_string(), value.clone()),
            None => definition.elevation_types.remove(name),
        };
    }

    /// Its text type `name` changed, or went, as a standard of the project's keeps it.
    pub fn standard_text_type_changed(&mut self, name: &str, value: Option<&crate::text::TextType>) {
        let Some(definition) = self.custom_standard_mut() else { return };
        match value {
            Some(value) => definition.text_types.insert(name.to_string(), value.clone()),
            None => definition.text_types.remove(name),
        };
    }

    /// A length rounded to the project's rounding, before the point: 1 to the nearest 10, 2 to 100, 3 to 1000 in its units.
    pub fn rounded_mm(&self, mm: f64) -> f64 {
        self.rounding.map_or(mm, |digits| self.units.round_before(mm, digits))
    }

    /// A length as the project shows it: in its units, to its decimals (`Units::length_to`), rounded as the project asks.
    pub fn length(&self, mm: f64) -> String {
        self.units.length_to(self.rounded_mm(mm), self.decimals)
    }

    /// An area in mm² as the project shows it, with its unit.
    pub fn area(&self, mm2: f64) -> (f64, &'static str) {
        self.display.area(self.units, mm2)
    }

    /// A volume in mm³ as the project shows it, with its unit.
    pub fn volume_shown(&self, mm3: f64) -> (f64, &'static str) {
        self.display.volume(self.units, mm3)
    }

    /// An angle in degrees as the project shows it, with its unit.
    pub fn angle(&self, degrees: f64) -> (f64, &'static str) {
        self.display.angle(degrees)
    }

    /// A slope in degrees as the project shows it (degrees or percent), with its unit.
    pub fn slope(&self, degrees: f64) -> (f64, &'static str) {
        self.display.slope(degrees)
    }

    /// A mass density in kg/m³ as the project shows it, with its unit.
    pub fn mass_density(&self, kg_m3: f64) -> (f64, &'static str) {
        self.display.mass_density(kg_m3)
    }

    /// A time in seconds as the project shows it, with its unit.
    pub fn time(&self, seconds: f64) -> (f64, &'static str) {
        self.display.time(seconds)
    }

    /// A speed in m/s as the project shows it, with its unit.
    pub fn speed(&self, m_s: f64) -> (f64, &'static str) {
        self.display.speed(m_s)
    }

    /// [`Model::length`] with its unit, as the desktop labels one (`Units::with_unit_to`).
    pub fn with_unit(&self, mm: f64) -> String {
        self.units.with_unit_to(self.rounded_mm(mm), self.decimals)
    }

    /// A length as a field to edit is filled, in the project's units and decimals (`Units::field_to`). When the project
    /// rounds it to another length, the field says the value itself in mm, so a field left alone keeps it.
    pub fn field(&self, mm: f64) -> String {
        let rounded = self.rounded_mm(mm);
        if rounded != mm { format!("{} mm", (mm * 1e3).round() / 1e3 + 0.0) } else { self.units.field_to(mm, self.decimals) }
    }

    /// The places after the point its lengths show: what `decimals` asks, else the fewest its units allow; none for inches and
    /// feet-inches, which show sixteenths.
    pub fn decimals_shown(&self) -> Option<u8> {
        let range = self.units.decimals()?;
        let fewest = self.units.fewest()?;
        Some(self.decimals.map_or(fewest, |d| d.clamp(*range.start(), *range.end())))
    }

    /// The signs a drawing label prints: the project's own, else the Length format's, `fallback` standing in for the
    /// signs that format leaves out, so a label keeps its own convention until the project sets one.
    pub fn drawing_signs(&self, fallback: crate::dims::Signs) -> crate::dims::Signs {
        match &self.signs {
            Some(signs) => signs.clone(),
            None => self.display.options(crate::units::Quantity::Length).signs(fallback),
        }
    }

    /// Adapt the project to the standard `reference` follows: sets the technical standard and optionally copies its line
    /// weights, object styles, annotation types and units into the project.
    pub fn apply_standard(
        &mut self,
        reference: crate::standards::StandardRef,
        line_weights: bool,
        object_styles: bool,
        units: bool,
        annotation_types: bool,
        dimension_types: bool,
    ) {
        self.standard = Some(reference);
        let definition = self.standard_definition().into_owned();
        let locked = self.standard_locked();
        self.adopt_dimension_types = dimension_types;
        if units {
            let was = self.units;
            if definition.default_units.imperial() && !self.units.imperial() {
                self.units = Units::FeetInches;
            } else if !definition.default_units.imperial() && self.units.imperial() {
                self.units = definition.default_units;
            }
            // The places of one unit are not another's.
            if self.units != was {
                self.decimals = None;
                self.rounding = None;
            }
        }
        if line_weights {
            self.line_weights = Some(definition.line_weights.clone());
        }
        if object_styles {
            for (category, style) in &definition.object_styles {
                self.object_styles.insert(category.clone(), *style);
            }
        }
        // Under a built-in standard a family of the project's with a different definition is kept, and the heading that
        // would draw it falls back to the built-in mark.
        let blocked: std::collections::BTreeSet<String> = if locked {
            definition
                .annotation_families
                .iter()
                .filter(|(name, family)| self.families.get(*name).is_some_and(|mine| mine != *family))
                .map(|(name, _)| name.clone())
                .collect()
        } else {
            std::collections::BTreeSet::new()
        };
        let heading = |h: &mut crate::headings::Heading| {
            if let Some(family) = &h.family
                && blocked.contains(&family.family)
            {
                h.family = None;
            }
        };
        if annotation_types {
            for (name, t) in &definition.level_heads {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.level_types.insert(name.clone(), t);
            }
            for (name, t) in &definition.spot_elevations {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.spot_elevation_types.insert(name.clone(), t);
            }
            for (name, t) in &definition.section_types {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.section_types.insert(name.clone(), t);
            }
            for (name, t) in &definition.elevation_types {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.elevation_types.insert(name.clone(), t);
            }
            for (name, t) in &definition.text_types {
                self.text_types.insert(name.clone(), t.clone());
            }
        } else {
            // The project keeps its own, but a type the standard owns must exist for it to own.
            for (name, t) in &definition.level_heads {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.level_types.entry(name.clone()).or_insert(t);
            }
            for (name, t) in &definition.spot_elevations {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.spot_elevation_types.entry(name.clone()).or_insert(t);
            }
            for (name, t) in &definition.section_types {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.section_types.entry(name.clone()).or_insert(t);
            }
            for (name, t) in &definition.elevation_types {
                let mut t = t.clone();
                heading(&mut t.heading);
                self.elevation_types.entry(name.clone()).or_insert(t);
            }
            for (name, t) in &definition.text_types {
                self.text_types.entry(name.clone()).or_insert_with(|| t.clone());
            }
        }
        // The annotation families the standard owns: under a built-in standard a family of the project's own with the same
        // name is never replaced; a standard of the project's owns its families and updates them.
        for (name, family) in &definition.annotation_families {
            if locked {
                self.families.entry(name.clone()).or_insert_with(|| family.clone());
            } else {
                self.families.insert(name.clone(), family.clone());
            }
        }
        if dimension_types {
            // The standard's dimension type becomes the project's, and every dimension already drawn takes it. Its adopted
            // level head and spot elevation do the same for their labels: the tab is one thing.
            let (name, dimension_type) = definition.standard_dimension();
            self.dimension_types.insert(name.clone(), dimension_type);
            let adopted_level = definition.adopted_level_head().map(|(name, t)| (name.clone(), t.clone()));
            let adopted_spot = definition.adopted_spot_elevation().map(|(name, t)| (name.clone(), t.clone()));
            let adopted_section = definition.adopted_section_type().map(|(name, t)| (name.clone(), t.clone()));
            let adopted_elevation = definition.adopted_elevation_type().map(|(name, t)| (name.clone(), t.clone()));
            if let Some((name, t)) = &adopted_level {
                self.level_types.insert(name.clone(), t.clone());
            }
            if let Some((name, t)) = &adopted_spot {
                self.spot_elevation_types.insert(name.clone(), t.clone());
            }
            if let Some((name, t)) = &adopted_section {
                self.section_types.insert(name.clone(), t.clone());
            }
            if let Some((name, t)) = &adopted_elevation {
                self.elevation_types.insert(name.clone(), t.clone());
            }
            for element in self.elements.values_mut() {
                match element {
                    Element::Dimension(dimension) => dimension.type_name = name.clone(),
                    Element::Dimension3D(dimension) => dimension.type_name = name.clone(),
                    Element::Level(level) => {
                        if let Some((name, _)) = &adopted_level {
                            level.type_name = Some(name.clone());
                        }
                    }
                    Element::Spot(spot) if !spot.coordinate => {
                        if let Some((name, _)) = &adopted_spot {
                            spot.type_name = Some(name.clone());
                        }
                    }
                    Element::Section(section) => {
                        if let Some((name, _)) = &adopted_section {
                            section.type_name = Some(name.clone());
                        }
                    }
                    Element::Elevation(section) => {
                        if let Some((name, _)) = &adopted_elevation {
                            section.type_name = Some(name.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// What its pens draw on paper: its own line weights, or those a project in its units starts with.
    pub fn line_weights(&self) -> std::borrow::Cow<'_, crate::pen::LineWeights> {
        match &self.line_weights {
            Some(lw) => std::borrow::Cow::Borrowed(lw),
            None => std::borrow::Cow::Owned(crate::pen::LineWeights::default_for(self.units)),
        }
    }

    /// An empty project with two levels and a few types to start from.
    pub fn new(name: &str) -> Model {
        Model::new_in(name, Language::English)
    }

    /// An empty project in `language`: its two levels named in it.
    pub fn new_in(name: &str, language: Language) -> Model {
        let standard = match language {
            Language::Portuguese => Some(crate::standards::StandardRef::Builtin(crate::standards::TechnicalStandard::Nbr)),
            _ => None,
        };
        let mut m = Model {
            format: FORMAT,
            name: name.into(),
            uid: fresh_uid(),
            units: Units::default(),
            decimals: None,
            signs: None,
            rounding: None,
            display: crate::units::DisplayUnits::default(),
            language,
            room_area: RoomArea::default(),
            halftone: crate::graphics::HALFTONE,
            next_id: FIRST_ID,
            types: Types::default().into(),
            materials: BTreeMap::new().into(),
            images: BTreeMap::new(),
            pdfs: BTreeMap::new(),
            clouds: BTreeMap::new(),
            cads: BTreeMap::new(),
            families: BTreeMap::new().into(),
            parameters: BTreeMap::new(),
            dictionaries: BTreeMap::new(),
            classification: Default::default(),
            parameter_map: BTreeMap::new(),
            view_filters: BTreeMap::new(),
            view_templates: graphics::starter_templates(language),
            phases: phasing::phases(language),
            phase_filters: phasing::filters(language),
            phase_overrides: phasing::overrides(),
            option_sets: BTreeMap::new(),
            line_weights: None,
            standard,
            standards: BTreeMap::new(),
            adopt_dimension_types: false,
            codes: Default::default(),
            building_code: None,
            stair_rules: None,
            building_codes: Vec::new(),
            object_styles: BTreeMap::new(),
            line_patterns: lines::patterns(language),
            line_styles: lines::styles(language),
            fill_patterns: fills::patterns(language),
            region_types: fills::region_types(language),
            text_types: crate::text::types(language),
            dimension_types: crate::dims::types(),
            spot_coordinate_types: crate::spots::types(),
            spot_elevation_types: crate::elevation_types::spot_types(),
            level_types: crate::elevation_types::level_types(),
            section_types: crate::headings::section_types(),
            elevation_types: crate::headings::elevation_types(),
            grid_types: crate::grids::types(language),
            detail_groups: BTreeMap::new(),
            model_groups: BTreeMap::new(),
            title_blocks: BTreeMap::new(),
            title_values: BTreeMap::new(),
            pinned: BTreeSet::new(),
            reinforcement: BTreeMap::new(),
            print_sets: BTreeMap::new(),
            publish_sets: BTreeMap::new(),
            voltages: crate::electrical::voltages(),
            distribution_systems: crate::electrical::distribution_systems(),
            wire_types: crate::electrical::wire_types(),
            georeference: None,
            spatial_guids: Default::default(),
            demand_factors: BTreeMap::new(),
            coordinates: crate::coordinates::Coordinates::named(language.word(crate::coordinates::INTERNAL)),
            elements: Elements::new(),
            library: crate::library::Library::default(),
            loaded: BTreeMap::new(),
            derived: Default::default(),
            code_cache: Default::default(),
        };
        // A library to start from: each material its colour, its cut's pattern and its surface's, and the texture it has.
        for (name, color, cut, surface, texture) in [
            (msg!("Brick"), [178, 92, 70], Pattern::Brick, Pattern::Brick, Some(Kind::Brick)),
            ("Insulation", [232, 214, 140], Pattern::Insulation, Pattern::None, Some(Kind::Insulation)),
            (msg!("Concrete block"), [176, 176, 170], Pattern::Crosshatch, Pattern::None, Some(Kind::Block)),
            ("Plaster", [238, 234, 224], Pattern::None, Pattern::None, Some(Kind::Plaster)),
            ("Concrete", [188, 188, 182], Pattern::Concrete, Pattern::None, Some(Kind::Concrete)),
            (msg!("Screed"), [206, 200, 188], Pattern::Concrete, Pattern::None, Some(Kind::Concrete)),
            ("Timber", [196, 154, 102], Pattern::Diagonal, Pattern::Horizontal, Some(Kind::Boards)),
            (msg!("Gypsum board"), [242, 242, 238], Pattern::None, Pattern::None, None),
            (msg!("Ceramic tile"), [222, 220, 210], Pattern::Solid, Pattern::Grid, Some(Kind::Tile)),
            (msg!("Roof tiles"), [170, 86, 64], Pattern::Solid, Pattern::Horizontal, Some(Kind::Roof)),
            ("Membrane", [70, 70, 74], Pattern::Solid, Pattern::None, None),
            ("Fabric", [176, 160, 136], Pattern::None, Pattern::None, Some(Kind::Fabric)),
            ("Porcelain", [244, 244, 240], Pattern::None, Pattern::None, None),
            ("Glass", [166, 200, 228], Pattern::None, Pattern::None, None),
            ("Metal", [150, 152, 158], Pattern::Solid, Pattern::None, Some(Kind::Metal)),
            ("PVC", [226, 226, 214], Pattern::Solid, Pattern::None, None),
            (msg!("Copper"), [184, 115, 51], Pattern::Solid, Pattern::None, Some(Kind::Metal)),
        ] {
            let texture = texture.map(Texture::new);
            // Glass is the one that lets the building behind it show.
            let transparency = if name == "Glass" { GLASS_TRANSPARENCY } else { 0 };
            let mass = crate::takeoff::density_of(name);
            m.materials.insert(
                language.word(name).into(),
                Material {
                    color,
                    cut,
                    surface,
                    texture,
                    transparency,
                    density: mass.density,
                    mass_per_m2: mass.per_area,
                    ..Material::default()
                },
            );
        }
        // Ground and finishes shown by a picture: an image fill on their surfaces in plan, the same picture their texture in 3D,
        // each a tile `size` mm across and up (the pictures' sources are in `assets/materials/README.md` and NOTICE).
        for (name, file, bytes, color, cut, size) in [
            (
                msg!("Grass"),
                "grass",
                &include_bytes!("../../assets/materials/grass.jpg")[..],
                [71, 85, 45],
                Pattern::None,
                [1000.0, 1000.0],
            ),
            (
                msg!("Gravel"),
                "gravel",
                &include_bytes!("../../assets/materials/gravel.jpg")[..],
                [106, 98, 70],
                Pattern::Concrete,
                [1000.0, 1000.0],
            ),
            (
                msg!("Wood"),
                "wood",
                &include_bytes!("../../assets/materials/wood.jpg")[..],
                [154, 112, 66],
                Pattern::Diagonal,
                [600.0, 600.0],
            ),
            (
                msg!("Paving"),
                "paving",
                &include_bytes!("../../assets/materials/paving.jpg")[..],
                [134, 135, 131],
                Pattern::Concrete,
                [800.0, 512.0],
            ),
            (
                msg!("Water"),
                "water",
                &include_bytes!("../../assets/materials/water.jpg")[..],
                [65, 175, 189],
                Pattern::None,
                [2000.0, 2000.0],
            ),
            // Pine is the starter framing types' members; OSB and MDF sheathe and line them.
            (
                msg!("Pine"),
                "pine",
                &include_bytes!("../../assets/materials/pine.jpg")[..],
                [218, 203, 167],
                Pattern::Diagonal,
                [600.0, 423.0],
            ),
            (msg!("OSB"), "osb", &include_bytes!("../../assets/materials/osb.jpg")[..], [225, 193, 139], Pattern::Diagonal, [600.0, 732.0]),
            (msg!("MDF"), "mdf", &include_bytes!("../../assets/materials/mdf.jpg")[..], [216, 164, 127], Pattern::Diagonal, [600.0, 600.0]),
            // Lap siding, the framed wall types' outside: four boards of 175 mm showing to the picture.
            (
                msg!("Siding"),
                "siding",
                &include_bytes!("../../assets/materials/siding.jpg")[..],
                [209, 198, 188],
                Pattern::Diagonal,
                [730.0, 700.0],
            ),
            (
                msg!("Marble"),
                "marble",
                &include_bytes!("../../assets/materials/marble.jpg")[..],
                [225, 226, 230],
                Pattern::None,
                [1200.0, 692.0],
            ),
        ] {
            let Some(picture) = Picture::bundled(file, bytes) else { continue };
            let id = picture.id();
            m.images.insert(id.clone(), picture);
            let fill = Texture { size, ..Texture::new(Kind::Image) };
            let fill = Texture { image: id, ..fill };
            // Water lets what lies under it show, half and half.
            let transparency = if name == "Water" { WATER_TRANSPARENCY } else { 0 };
            let mass = crate::takeoff::density_of(name);
            let material = Material {
                color,
                cut,
                surface_image: Some(fill.clone()),
                texture: Some(fill),
                transparency,
                density: mass.density,
                mass_per_m2: mass.per_area,
                ..Material::default()
            };
            m.materials.insert(language.word(name).into(), material);
        }
        m.families = crate::family::library(language).into();
        for (n, t) in [("Generic - 200mm", 200.0), ("Interior - 100mm", 100.0)] {
            m.types.wall.insert(n.into(), WallType { thickness: t, layers: Vec::new(), curtain: None, framing: None });
        }
        // An exterior wall's layers, outside in: brick, insulation, a block core, plaster.
        let layer = |function, material: &str, thickness| Layer {
            function,
            material: language.word(material).into(),
            thickness,
            ..Layer::default()
        };
        let layers = vec![
            layer(Function::Finish, "Brick", 100.0),
            layer(Function::Thermal, "Insulation", 50.0),
            layer(Function::Structure, "Concrete block", 140.0),
            layer(Function::Finish, "Plaster", 10.0),
        ];
        m.types.wall.insert("Exterior - 300mm".into(), WallType { thickness: 300.0, layers, curtain: None, framing: None });
        // Timber frame walls, siding outside, gypsum board each side of a stud layer of pine, framed: 89 mm of 2x4s, 160 of
        // KVH 60x160.
        let pine = language.word(msg!("Pine")).to_string();
        for (name, studs, framing) in
            [("Timber Frame - 134mm", 89.0, crate::framing::DEFAULT_TYPE), ("Timber Frame - 205mm", 160.0, crate::framing::EUROPEAN_TYPE)]
        {
            let layers = vec![
                layer(Function::Finish, msg!("Siding"), SIDING),
                layer(Function::Finish, msg!("Gypsum board"), 12.5),
                Layer { framed: true, ..layer(Function::Structure, msg!("Pine"), studs) },
                layer(Function::Finish, msg!("Gypsum board"), 12.5),
            ];
            let thickness = SIDING + studs + 25.0;
            m.types.wall.insert(name.into(), WallType { thickness, layers, curtain: None, framing: Some(framing.into()) });
        }
        // A framed exterior wall, outside in: siding on rigid insulation over OSB sheathing on 2x6 studs, gypsum board inside.
        let exterior = vec![
            layer(Function::Finish, msg!("Siding"), SIDING),
            layer(Function::Thermal, "Insulation", 50.0),
            layer(Function::Substrate, msg!("OSB"), 12.0),
            Layer { framed: true, ..layer(Function::Structure, msg!("Pine"), 140.0) },
            layer(Function::Finish, msg!("Gypsum board"), 13.0),
        ];
        let framing = Some(crate::framing::EXTERIOR_TYPE.into());
        m.types
            .wall
            .insert("Timber Frame Exterior - 235mm".into(), WallType { thickness: 235.0, layers: exterior, curtain: None, framing });
        // The framing types a new project starts with: North American 2x4s and 2x6s 16" on centre, and German KVH 60x160 at 625.
        m.types.framing.insert(crate::framing::DEFAULT_TYPE.into(), crate::framing::FramingType::american(Some(pine.clone())));
        m.types.framing.insert(crate::framing::EXTERIOR_TYPE.into(), crate::framing::FramingType::exterior(Some(pine.clone())));
        m.types.framing.insert(crate::framing::EUROPEAN_TYPE.into(), crate::framing::FramingType::european(Some(pine)));
        m.types.floor.insert("Generic - 200mm".into(), FloorType { thickness: 200.0, layers: Vec::new(), framing: None });
        m.types.toposolid.insert("Generic - 300mm".into(), FloorType { thickness: 300.0, layers: Vec::new(), framing: None });
        for (n, w) in [("Single 900 x 2100", 900.0), ("Single 800 x 2100", 800.0)] {
            m.types.door.insert(n.into(), OpeningType { width: w, height: 2100.0, sill: 0.0, operation: None });
        }
        for (n, w, h, s) in [("Fixed 1200 x 1500", 1200.0, 1500.0, 900.0), ("Fixed 600 x 900", 600.0, 900.0, 1100.0)] {
            m.types.window.insert(n.into(), OpeningType { width: w, height: h, sill: s, operation: None });
        }
        m.types.column.insert("Rectangular 400 x 400".into(), ColumnType { width: 400.0, depth: 400.0, round: false, profile: None });
        m.types.column.insert("Round 300".into(), ColumnType { width: 300.0, depth: 300.0, round: true, profile: None });
        // The structure's: concrete columns, footings, beams and strip footings.
        for (n, w, d, round) in [
            ("Concrete 300 x 300", 300.0, 300.0, false),
            ("Concrete 200 x 500", 200.0, 500.0, false),
            ("Concrete Round 400", 400.0, 400.0, true),
        ] {
            m.types.structural_column.insert(n.into(), ColumnType { width: w, depth: d, round, profile: None });
        }
        for (n, w) in [("Footing 1200 x 1200", 1200.0), ("Footing 1500 x 1500", 1500.0)] {
            m.types.footing.insert(n.into(), ColumnType { width: w, depth: w, round: false, profile: None });
        }
        let run = |width, depth, round, material: &str| RunType {
            width,
            depth,
            round,
            material: language.word(material).into(),
            profile: None,
            clear_section: None,
        };
        let beams = [
            ("Beam 200 x 500", run(200.0, 500.0, false, "Concrete")),
            ("Beam 150 x 400", run(150.0, 400.0, false, "Concrete")),
            ("Steel Tube 150", run(150.0, 150.0, true, "Metal")),
        ];
        m.types.runs.insert("beam".into(), beams.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        m.types.runs.insert("stripfooting".into(), BTreeMap::from([("Strip 600 x 300".to_string(), run(600.0, 300.0, false, "Concrete"))]));
        // The plumbing's: PVC for cold water and drains (outside diameters, mm) and copper for hot water.
        let pipes = [
            ("PVC 25", run(25.0, 25.0, true, "PVC")),
            ("PVC 50", run(50.0, 50.0, true, "PVC")),
            ("PVC 110", run(110.0, 110.0, true, "PVC")),
            ("Copper 22", run(22.0, 22.0, true, "Copper")),
        ];
        m.types.runs.insert("pipe".into(), pipes.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        // The electrical's: PVC and steel conduits (eletrodutos), perforated trays (eletrocalhas) and wires, by their outside size.
        let conduits = [
            ("PVC 20", run(20.0, 20.0, true, "PVC")),
            ("PVC 25", run(25.0, 25.0, true, "PVC")),
            ("PVC 32", run(32.0, 32.0, true, "PVC")),
            ("Steel 25", run(25.0, 25.0, true, "Metal")),
        ];
        m.types.runs.insert("conduit".into(), conduits.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let trays = [
            ("Perforated 100 x 50", run(100.0, 50.0, false, "Metal")),
            ("Perforated 200 x 50", run(200.0, 50.0, false, "Metal")),
            ("Perforated 300 x 100", run(300.0, 100.0, false, "Metal")),
        ];
        m.types.runs.insert("cabletray".into(), trays.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let ducts = [
            ("Rectangular 400 x 300", run(400.0, 300.0, false, "Metal")),
            ("Rectangular 600 x 400", run(600.0, 400.0, false, "Metal")),
            ("Round 300", run(300.0, 300.0, true, "Metal")),
        ];
        m.types.runs.insert("duct".into(), ducts.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let wires = [
            ("Wire 2.5", run(4.0, 4.0, true, "Copper")),
            ("Wire 4", run(5.0, 5.0, true, "Copper")),
            ("Wire 6", run(6.5, 6.5, true, "Copper")),
        ];
        // Lightning protection (NBR 5419): down conductors in steel, copper or flat steel strip, earthing conductors in bare copper.
        let down = [
            ("Steel 8", run(8.0, 8.0, true, "Metal")),
            ("Copper 8", run(8.0, 8.0, true, "Copper")),
            ("Flat 25 x 3", run(25.0, 3.0, false, "Metal")),
        ];
        m.types.runs.insert("downconductor".into(), down.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let ground = [("Copper 9", run(9.0, 9.0, true, "Copper")), ("Steel 8", run(8.0, 8.0, true, "Metal"))];
        m.types.runs.insert("groundconductor".into(), ground.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        // Data and voice cabling (NBR 14565): twisted pair by category, and an optical cable.
        let cables =
            [("Cat6", run(6.0, 6.0, true, "PVC")), ("Cat6A", run(7.5, 7.5, true, "PVC")), ("Optical 3", run(3.0, 3.0, true, "PVC"))];
        m.types.runs.insert("cable".into(), cables.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        m.types.runs.insert("wire".into(), wires.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        // The electrical's: PVC and steel conduits (eletrodutos), perforated trays (eletrocalhas) and wires, by their outside size.
        let conduits = [
            ("PVC 20", run(20.0, 20.0, true, "PVC")),
            ("PVC 25", run(25.0, 25.0, true, "PVC")),
            ("PVC 32", run(32.0, 32.0, true, "PVC")),
            ("Steel 25", run(25.0, 25.0, true, "Metal")),
        ];
        m.types.runs.insert("conduit".into(), conduits.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let trays = [
            ("Perforated 100 x 50", run(100.0, 50.0, false, "Metal")),
            ("Perforated 200 x 50", run(200.0, 50.0, false, "Metal")),
            ("Perforated 300 x 100", run(300.0, 100.0, false, "Metal")),
        ];
        m.types.runs.insert("cabletray".into(), trays.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let ducts = [
            ("Rectangular 400 x 300", run(400.0, 300.0, false, "Metal")),
            ("Rectangular 600 x 400", run(600.0, 400.0, false, "Metal")),
            ("Round 300", run(300.0, 300.0, true, "Metal")),
        ];
        m.types.runs.insert("duct".into(), ducts.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        let wires = [
            ("Wire 2.5", run(4.0, 4.0, true, "Copper")),
            ("Wire 4", run(5.0, 5.0, true, "Copper")),
            ("Wire 6", run(6.5, 6.5, true, "Copper")),
        ];
        m.types.runs.insert("wire".into(), wires.into_iter().map(|(n, t)| (n.to_string(), t)).collect());
        m.types.roof.insert("Generic - 300mm".into(), RoofType { thickness: 300.0, layers: Vec::new(), framing: None });
        m.types.ceiling.insert("Generic - 20mm".into(), CeilingType { thickness: 20.0, grid: 0.0, layers: Vec::new() });
        m.types.ceiling.insert("Tile 600 x 600".into(), CeilingType { thickness: 20.0, grid: 600.0, layers: Vec::new() });
        m.types.railing.insert("Railing - 1000mm".into(), RailingType { height: 1000.0, spacing: 120.0, ..RailingType::default() });
        starter_railings(&mut m, language);
        m.types.room.insert(ROOM_TYPE.into(), RoomType::default());
        m.types.stair = stair_types();
        m.types.ramp = ramp_types();
        crate::curtain::starter_types(&mut m);
        let level = language.word("Level");
        m.insert(Element::Level(Level::new(format!("{level} 1"), 0.0)));
        m.insert(Element::Level(Level::new(format!("{level} 2"), 3000.0)));
        m.sync_library();
        m
    }

    /// Every type that may have layers: its category, name, thickness and layers.
    pub fn layered_types(&self) -> impl Iterator<Item = (&'static str, &str, f64, &[Layer])> + '_ {
        let t = &self.types;
        let walls = t.wall.iter().map(|(n, x)| ("wall", n.as_str(), x.thickness, x.layers.as_slice()));
        let floors = t.floor.iter().map(|(n, x)| ("floor", n.as_str(), x.thickness, x.layers.as_slice()));
        let roofs = t.roof.iter().map(|(n, x)| ("roof", n.as_str(), x.thickness, x.layers.as_slice()));
        let ceilings = t.ceiling.iter().map(|(n, x)| ("ceiling", n.as_str(), x.thickness, x.layers.as_slice()));
        let toposolids = t.toposolid.iter().map(|(n, x)| ("toposolid", n.as_str(), x.thickness, x.layers.as_slice()));
        let ramps = t.ramp.iter().map(|(n, x)| ("ramp", n.as_str(), x.thickness, x.layers.as_slice()));
        walls.chain(floors).chain(roofs).chain(ceilings).chain(toposolids).chain(ramps)
    }

    /// The layers of type `name` of `category`, a wall's from its exterior in, the others' from
    /// the top down; none for a type without layers.
    pub fn type_layers(&self, category: &str, name: &str) -> &[Layer] {
        self.layered_types().find(|(c, n, ..)| *c == category && *n == name).map_or(&[], |(.., l)| l)
    }

    /// Every type's layers, to change.
    pub fn layers_mut(&mut self) -> impl Iterator<Item = &mut Layer> {
        let Types { wall, floor, roof, ceiling, toposolid, ramp, .. } = &mut *self.types;
        (wall.values_mut().flat_map(|t| t.layers.iter_mut()))
            .chain(floor.values_mut().flat_map(|t| t.layers.iter_mut()))
            .chain(roof.values_mut().flat_map(|t| t.layers.iter_mut()))
            .chain(ceiling.values_mut().flat_map(|t| t.layers.iter_mut()))
            .chain(toposolid.values_mut().flat_map(|t| t.layers.iter_mut()))
            .chain(ramp.values_mut().flat_map(|t| t.layers.iter_mut()))
    }

    /// `base`'s materials and images put in this model's library, over its own of the same name: what a scratch project a
    /// family is previewed in holds, so the family looks as it would in `base`. Its own stay, since its starter families name
    /// them: a project in another language has other names for them (#609).
    pub fn preview_library(&mut self, base: &Model) {
        self.materials.extend(base.materials.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.images.extend(base.images.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    /// Every material the types' layers and railing parts name that the library hasn't, put in it: what a project
    /// from before the library, or a file from elsewhere, comes in with.
    pub fn adopt_materials(&mut self) {
        let mut named: Vec<String> = self.layered_types().flat_map(|(.., l)| l.iter().map(|l| l.material.clone())).collect();
        named.extend(self.families.values().flat_map(|f| f.materials()).map(String::from));
        named.extend(self.types.runs.values().flat_map(|t| t.values().map(|t| t.material.clone())));
        for t in self.types.railing.values() {
            named.extend(t.rails.iter().map(|r| r.material.clone()));
            named.extend(t.posts.iter().map(|p| p.material.clone()));
            named.extend(t.panel.iter().map(|p| p.material.clone()));
        }
        named.extend(self.elements.values().flat_map(|e| self.component_materials(e)).map(String::from));
        named.extend(self.elements.values().flat_map(shape_materials).map(String::from));
        for n in named.into_iter().filter(|n| !n.is_empty()) {
            self.materials.entry(n).or_default();
        }
    }

    /// The materials component `e` names itself, in its material parameters.
    pub(super) fn component_materials<'a>(&self, e: &'a Element) -> Vec<&'a str> {
        let (Some((family, _)), Some(params)) = (e.family(), e.params()) else { return Vec::new() };
        let Some(f) = self.families.get(family) else { return Vec::new() };
        params.iter().filter(|(k, _)| f.material_parameter(k)).filter_map(|(_, v)| v.as_str()).collect()
    }

    /// What names material `name` besides the types' layers: a family, or a component of one.
    pub fn material_user(&self, name: &str) -> Option<String> {
        if let Some((n, _)) = self.families.iter().find(|(_, f)| f.materials().contains(&name)) {
            return Some(format!("family `{n}`"));
        }
        let painted = |e: &Element| {
            e.params().and_then(|p| p.get(crate::paint::KEY)?.as_object()).is_some_and(|o| o.values().any(|v| v.as_str() == Some(name)))
        };
        if let Some((id, e)) = self.elements.iter().find(|(_, e)| painted(e)) {
            return Some(format!("the paint of {} {id}", e.category()));
        }
        if let Some((id, e)) = self.elements.iter().find(|(_, e)| shape_materials(e).any(|m| m == name)) {
            return Some(format!("the imported shape of {} {id}", e.category()));
        }
        self.elements.iter().find(|(_, e)| self.component_materials(e).contains(&name)).map(|(id, _)| format!("component {id}"))
    }

    /// Whether the families' shared parameters agree: a shared GUID is one name and one kind wherever a family holds it, and
    /// a name is one shared GUID, so a schedule's column of it is one parameter.
    pub(super) fn check_shared_parameters(&self) -> Result<(), String> {
        let mut by_guid: BTreeMap<Guid, (&str, &crate::family::Parameter)> = BTreeMap::new();
        let mut by_name: BTreeMap<&str, (&str, Guid)> = BTreeMap::new();
        for (n, f) in &self.families {
            for p in &f.parameters {
                let Some(g) = p.shared else { continue };
                let who = format!("family `{n}`: parameter `{}` is shared as {g}", p.name);
                if let Some((other, q)) = by_guid.get(&g) {
                    if q.name != p.name {
                        return Err(format!("{who}, which family `{other}` calls `{}`; a shared parameter has one name", q.name));
                    }
                    if q.kind != p.kind {
                        return Err(format!("{who}, which family `{other}` holds as {}, not {}", q.kind.said(), p.kind.said()));
                    }
                }
                if let Some((other, h)) = by_name.get(p.name.as_str())
                    && *h != g
                {
                    return Err(format!("{who}, but family `{other}` shares `{}` as {h}: one name is one shared parameter", p.name));
                }
                by_guid.entry(g).or_insert((n, p));
                by_name.entry(p.name.as_str()).or_insert((n, g));
            }
        }
        Ok(())
    }

    /// Whether the values `params` give an element of family `name` are its instance parameters' own: what the
    /// element sets of the family are instance parameters, none worked out by a formula, materials in the library.
    pub(super) fn family_values_ok(
        &self,
        who: &str,
        name: &str,
        f: &Family,
        params: &BTreeMap<String, serde_json::Value>,
    ) -> Result<(), String> {
        for (k, v) in params {
            let Some(p) = f.parameters.iter().find(|p| p.name == *k) else { continue };
            if !p.instance {
                return Err(format!("{who}: `{k}` is a type parameter of `{name}`; change it in its type, with `family`"));
            }
            if let Some(f) = p.driven() {
                return Err(format!(
                    "{who}: `{k}` is worked out by its formula `{f}`; change the formula in family `{name}`, or take it away to set `{k}`"
                ));
            }
            if p.reporting {
                return Err(format!("{who}: `{k}` is a reporting parameter: its dimension says what it is, and nothing sets it"));
            }
            // A pivot's swing within its limits (F7d).
            if let crate::family::Val::Number(n) = crate::family::read(p, v).map_err(|e| format!("{who}: {e}"))? {
                f.pivot_value_ok(k, n).map_err(|e| format!("{who}: {e}"))?;
            }
            if let crate::family::Val::Text(m) = crate::family::read(p, v).map_err(|e| format!("{who}: {e}"))?
                && p.kind == crate::family::Kind::Material
                && !m.is_empty()
                && !self.materials.contains_key(&m)
            {
                return Err(format!("{who}: material `{m}` isn't in the library; add it with `material`"));
            }
        }
        Ok(())
    }

    /// Material `from`, renamed `to` in the families and their components.
    pub fn rename_material_in_families(&mut self, from: &str, to: &str) {
        for f in self.families.values_mut() {
            f.rename_material(from, to);
        }
        let Model { families, elements, .. } = self;
        for e in elements.values_mut() {
            // Paint of it, on any face.
            if let Some(serde_json::Value::Object(paint)) = e.params_mut().and_then(|p| p.get_mut(crate::paint::KEY)) {
                for v in paint.values_mut().filter(|v| v.as_str() == Some(from)) {
                    *v = serde_json::Value::String(to.into());
                }
            }
            // The parts of its imported shape drawn in it.
            for p in e.imported_mut().into_iter().flatten().flat_map(|s| s.parts.iter_mut()).filter(|p| p.material == from) {
                p.material = to.to_string();
            }
            if let Some(f) = e.family().and_then(|(f, _)| families.get(f))
                && let Some(params) = e.params_mut()
            {
                for (k, v) in params.iter_mut() {
                    if f.material_parameter(k) && v.as_str() == Some(from) {
                        *v = serde_json::Value::String(to.into());
                    }
                }
            }
        }
    }

    /// Adaptive component `c`'s family evaluated on its frames (the family's test placement without frames of its own), in
    /// its own axes, unmirrored.
    pub fn component_adaptive_evaluation(&self, c: &Component) -> Result<crate::adaptive::Evaluation, String> {
        let family = self.families.get(&c.family).ok_or("Unknown family")?;
        let definition = family.adaptive.as_ref().ok_or("Family is not adaptive")?;
        let values = family.values(&c.type_name, &c.params)?;
        Ok(definition.evaluate(&values, c.adaptive.as_ref().unwrap_or(&definition.preview)))
    }

    /// Component `c`'s own axes in the project: at its point, up its level's elevation and its offset, turned by its angle.
    pub fn component_axes(&self, c: &Component) -> Result<crate::adaptive::Frame, String> {
        crate::adaptive::Frame::at([c.at.0, c.at.1, self.elevation(c.level) + c.offset]).transformed([0.; 3], [0., 0., c.angle])
    }

    /// Adaptive component `c`'s placement in its own axes, a frame for every adaptive point: its own, else the family's
    /// test placement's, else the point's in the family. None for a component of a family that isn't adaptive.
    pub fn adaptive_placement(&self, c: &Component) -> Option<crate::adaptive::Placement> {
        let d = self.families.get(&c.family)?.adaptive.as_ref()?;
        Some(d.completed(c.adaptive.as_ref().unwrap_or(&d.preview)))
    }

    /// Adaptive component `c`'s adaptive points in the project, by number: where its grips are and what a placement snaps to.
    pub fn adaptive_points(&self, c: &Component) -> Vec<(u32, crate::adaptive::Frame)> {
        let (Some(placement), Ok(axes)) = (self.adaptive_placement(c), self.component_axes(c)) else { return Vec::new() };
        placement.frames.iter().filter_map(|(n, f)| f.from_local(axes, c.mirrored).ok().map(|f| (*n, f))).collect()
    }

    /// What component `c`'s shape in its own axes is built from: its family, type, mirroring, and of its own values those its
    /// family evaluates, with its adaptive placement. Paint, phase, design-option and project parameters' values live in
    /// `params` too, but no form reads them ([`crate::family::Family::values`] reads its own parameters by name), so copies
    /// differing only in them, as an IFC's copies of one shape do, are built once.
    pub(crate) fn shape_key(&self, c: &Component) -> crate::component_geometry::Key {
        let params = self.families.get(&c.family).map(|family| {
            c.params.iter().filter(|(name, _)| family.parameters.iter().any(|p| p.name == **name)).collect::<BTreeMap<_, _>>()
        });
        (c.family.clone(), c.type_name.clone(), c.mirrored, serde_json::to_string(&(&params, &c.adaptive)).unwrap_or_default())
    }

    /// Component `c`'s solids in its own axes, mirrored if it is: each visible form's triangles, its
    /// outline seen from above, from its bottom to its top over its base, what it's made of; none
    /// for one that doesn't build.
    pub fn component_local_pieces(&self, c: &Component) -> Vec<Piece> {
        let Some(f) = self.families.get(&c.family) else { return Vec::new() };
        let Ok(pieces) = f.values(&c.type_name, &c.params).and_then(|v| f.pieces_at(&v, c.adaptive.as_ref())) else { return Vec::new() };
        if !c.mirrored {
            return pieces;
        }
        // Mirrored, its y turns about its x, and so do its triangles' and outlines' windings.
        let flip = |p: [f64; 3]| [p[0], -p[1], p[2]];
        pieces
            .into_iter()
            .map(|pc| Piece {
                tris: pc.tris.iter().map(|[a, b, t]| [flip(*a), flip(*t), flip(*b)]).collect(),
                outline: pc.outline.iter().rev().map(|q| P2(q.0, -q.1)).collect(),
                holes: pc.holes.iter().map(|h| h.iter().rev().map(|q| P2(q.0, -q.1)).collect()).collect(),
                ..pc
            })
            .collect()
    }

    /// Component `c`'s plan marks in the model: its family's symbols in its own axes, mirrored if it is, turned and moved to
    /// where it stands. A label is lettered upright in the family's axes, so it turns (and mirrors) with the component.
    pub fn component_marks(&self, c: &Component) -> Vec<crate::family::Mark> {
        self.component_marks_at(c, None)
    }

    /// [`Model::component_marks`] that a plan at detail level `detail` draws ([`crate::family::Family::marks_in`]).
    pub fn component_marks_in(&self, c: &Component, detail: crate::graphics::Detail) -> Vec<crate::family::Mark> {
        self.component_marks_at(c, Some(detail))
    }

    pub(super) fn component_marks_at(&self, c: &Component, detail: Option<crate::graphics::Detail>) -> Vec<crate::family::Mark> {
        let Some(f) = self.families.get(&c.family) else { return Vec::new() };
        if f.symbols.is_empty() {
            return Vec::new();
        }
        // Tilted with its plane, it has no plan of its own to draw its symbols in.
        let placed = self.component_placement(c);
        if !placed.upright {
            return Vec::new();
        }
        let marks = f.values(&c.type_name, &c.params).and_then(|v| match detail {
            Some(d) => f.marks_in(&v, d).map(|m| m.into_iter().map(|(k, _)| k).collect()),
            None => f.marks(&v),
        });
        let Ok(marks) = marks else { return Vec::new() };
        let flip = if c.mirrored { -1.0 } else { 1.0 };
        let place = |q: P2| {
            let p = placed.place([q.0, flip * q.1, 0.0]);
            P2(p[0], p[1])
        };
        marks.iter().map(|k| k.map(place)).collect()
    }

    /// The lines dimensions measure to on component `c` in plan, as Revit's dimension a family instance: its family's
    /// reference planes that stand upright and are a reference (Strong, Weak, or one of the named sides and middles; not Not
    /// a Reference), each where it stands for the component's values ([`crate::family::Family::flexed`]), mirrored if it is,
    /// turned and moved to where it stands, as its symbols are. Its datums are its centre lines: Center (Front/Back), along
    /// it, its `Centre`, and Center (Left/Right), across it, its `Across`; every other plane is `Plane`, by its GUID. The weak
    /// ones come last, so where planes lie over each other the nearest taken is a strong or a named one, as Revit prefers.
    /// None for a component tilted off the plan or placed by adaptive points, or whose family doesn't work out.
    pub fn component_reference_lines(&self, c: &Component) -> Vec<(Face, Line)> {
        let Some(f) = self.families.get(&c.family) else { return Vec::new() };
        let placed = self.component_placement(c);
        if !placed.upright || self.placed_by_points(c) {
            return Vec::new();
        }
        let Ok(values) = f.values(&c.type_name, &c.params) else { return Vec::new() };
        let Ok(flexed) = f.flexed(&values) else { return Vec::new() };
        let flip = if c.mirrored { -1.0 } else { 1.0 };
        let place = |p: [f64; 3]| {
            let q = placed.place([p[0], flip * p[1], 0.0]);
            P2(q[0], q[1])
        };
        // Upright: the plane's up runs plumb, so plan sees it edge on, as its line.
        let upright = |u: [f64; 3]| u[2].abs() > 0.0 && u[0].hypot(u[1]) <= 1e-9 * u[2].abs();
        let mut lines: Vec<(bool, Face, Line)> = flexed
            .planes
            .iter()
            .filter(|pl| !pl.level && pl.reference != crate::family::Reference::NotAReference && upright(pl.up))
            .filter_map(|pl| {
                let face = match pl.guid {
                    g if g == crate::family::CENTER_FRONT_BACK => Face::Centre,
                    g if g == crate::family::CENTER_LEFT_RIGHT => Face::Across,
                    g if g.is_nil() => return None,
                    g => Face::Plane(g),
                };
                let (a, b) = (place(pl.start), place(pl.end));
                let weak = pl.reference == crate::family::Reference::Weak;
                (a.dist(b) > 1e-6 && a.is_finite() && b.is_finite()).then_some((weak, face, (a, b)))
            })
            .collect();
        // A stable sort: the family's own order stands within the strong ones and within the weak.
        lines.sort_by_key(|(weak, ..)| *weak);
        lines.into_iter().map(|(_, face, l)| (face, l)).collect()
    }

    /// Where component `c`'s room is found from: its family's room calculation point for its values, mirrored, turned and
    /// moved with it to where it stands (x, y and the height over the project's origin); its insertion point where its family
    /// has none, or the point doesn't work out.
    pub fn component_room_point(&self, c: &Component) -> [f64; 3] {
        let placed = self.component_placement(c);
        let local =
            self.families.get(&c.family).and_then(|f| f.values(&c.type_name, &c.params).ok().and_then(|v| f.room_point(&v).ok().flatten()));
        let Some([x, y, z]) = local else { return placed.insertion };
        placed.place([x, if c.mirrored { -y } else { y }, z])
    }

    /// Component `c`'s connectors, worked out for its type and values, with their place and the way they face in the
    /// model: mirrored if it is, then placed as its family's axes are ([`Model::component_placement`]), so one hosted on a
    /// tilted plane or a face carries them with it (a connector without a place has neither). None for a component whose
    /// family has none or doesn't work out.
    pub fn component_connectors(&self, c: &Component) -> Vec<crate::family::PlacedConnector> {
        let Some(f) = self.families.get(&c.family) else { return Vec::new() };
        let Ok(connectors) = f.connector_values(&c.type_name, &c.params) else { return Vec::new() };
        let placed = self.component_placement(c);
        let flip = |p: [f64; 3]| [p[0], if c.mirrored { -p[1] } else { p[1] }, p[2]];
        let [a, b, z] = placed.axes;
        let turn = |p: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| p[0] * a[i] + p[1] * b[i] + p[2] * z[i]) };
        connectors
            .into_iter()
            .map(|k| {
                let at = k.at.map(|p| placed.place(flip(p)));
                let dir = k.direction.map(|d| turn(flip(d)));
                (k, at, dir)
            })
            .collect()
    }

    /// Component `c`'s solids in the model: its own, placed where it stands ([`Model::component_placement`]).
    pub fn component_pieces(&self, c: &Component) -> Vec<Piece> {
        let placed = self.component_placement(c);
        self.component_local_pieces(c).iter().map(|pc| placed.piece(pc)).collect()
    }

    /// Adds an element unchecked; the engine runs [`Model::check`] after every command.
    /// It's given the next id and a new GUID.
    pub fn insert(&mut self, e: Element) -> Id {
        let id = self.fresh_id();
        self.elements.insert(id, e);
        id
    }

    /// Every element's id has six digits or more, and what an element points at is an element of the project, by its GUID.
    /// The library's ids and GUIDs are those of what it has, no name is a GUID, and no id or GUID is two things'.
    pub(super) fn check_ids(&self) -> Result<(), String> {
        self.check_ids_of(self.elements.iter().map(|(id, e)| (*id, e)), self.library_in_step())
    }

    /// The library's ids and GUIDs as [`Model::check_ids`] asks, whether it is `in_step`, and of the elements, those of
    /// `elements`.
    pub(super) fn check_ids_of<'a>(&self, elements: impl Iterator<Item = (Id, &'a Element)>, in_step: bool) -> Result<(), String> {
        if !in_step {
            return Err("the library's ids and GUIDs are not those of what it has".into());
        }
        for (id, e) in self.library.entries() {
            if id < FIRST_ID {
                return Err(format!("{} `{}`: ids start at {FIRST_ID}", e.kind.label(), e.name));
            }
            if self.elements.contains_key(id) {
                return Err(format!("{} `{}` and element {id} have the same id", e.kind.label(), e.name));
            }
            if self.elements.contains_key(e.guid) {
                return Err(format!("{} `{}` has the GUID of element {}", e.kind.label(), e.name, self.shown(e.guid)));
            }
            if Guid::parse(&e.name).is_some_and(|g| g.pending().is_none()) {
                return Err(format!("{} `{}`: a name isn't a GUID; name it otherwise", e.kind.label(), e.name));
            }
        }
        for (id, e) in elements {
            if id < FIRST_ID {
                return Err(format!("element {id}: ids start at {FIRST_ID}"));
            }
            for g in e.refs() {
                match g.pending() {
                    Some(n) if self.elements.contains_key(n) => {
                        return Err(format!("{} {id} points at element {n} by its id, not its GUID", e.category()));
                    }
                    Some(n) => return Err(format!("{} {id} points at element {n}, which the project hasn't", e.category())),
                    None if !self.elements.contains_key(g) => {
                        return Err(format!("{} {id} points at {g}, which no element of the project is", e.category()));
                    }
                    None => {}
                }
            }
        }
        Ok(())
    }

    /// A project read from a file: from an older format, brought up to this one; from a newer, refused, saying so.
    pub fn from_json(text: &str) -> Result<Model, String> {
        Model::read(text).map(|(m, _)| m)
    }

    /// Read from a project file, with what this BIMCraft doesn't know of it left out: a field a newer one added, or a
    /// misspelled one. The fields left out come back as JSON pointers into the file (`/elements/100004/finish`). A file
    /// of a newer format is refused whole, since what changed may be more than a field.
    pub fn read(text: &str) -> Result<(Model, Vec<String>), String> {
        Model::read_within(text, &crate::memory::Budget::none())
    }

    /// [`Model::read`], stopped with an error, before it takes more, when the process has allocated past `budget`
    /// (`memory.rs`): the values, then each element, are checked as they are read.
    pub fn read_within(text: &str, budget: &crate::memory::Budget) -> Result<(Model, Vec<String>), String> {
        if let Some(read) = Model::read_on_every_core(text, budget)? {
            return Ok(read);
        }
        Model::read_whole(text, budget)
    }

    /// [`Model::read_within`] with the elements read on every core: each one strictly, and only one that fails that looked into
    /// for what this version doesn't know, as [`Model::read_whole`] looks into all of them. None where the file is one the
    /// whole read must take (from before pens, of a newer format, not an object, or with an element that fails even so), so its
    /// error, and what it leaves out, are what they always were. The other way is the oracle (`a_file_read_on_every_core_..`).
    pub(crate) fn read_on_every_core(text: &str, budget: &crate::memory::Budget) -> Result<Option<(Model, Vec<String>)>, String> {
        use crate::lenient;
        use rayon::prelude::*;
        use serde_json::Value;
        use serde_json::value::RawValue;
        // One pass over the text: the elements' map read into its entries' raw text, the rest of the top kept as raw text too.
        let Ok(TopLevel { rest: top, elements }) = serde_json::from_str::<TopLevel>(text) else { return Ok(None) };
        let format = match top.get("format") {
            None => 0,
            Some(raw) => match serde_json::from_str::<u64>(raw.get()) {
                Ok(f) => f,
                Err(_) => return Ok(None),
            },
        };
        if !(4..=u64::from(FORMAT)).contains(&format) {
            return Ok(None);
        }
        let Some(raw) = elements else { return Ok(None) };
        let raw: Vec<(String, &RawValue)> = raw.into_iter().collect();
        /// An element as a file holds it: its id, its GUID if it has one, it, and the fields of it left out.
        type Read = (Id, Option<Guid>, Element, Vec<String>);
        let one = |(key, raw): &(String, &RawValue)| -> Option<Read> {
            let id: Id = key.parse().ok()?;
            let mut v: Value = serde_json::from_str(raw.get()).ok()?;
            let guid = match v.as_object_mut()?.remove("guid") {
                Some(g) => Some(Guid::deserialize(g).ok()?),
                None => None,
            };
            if let Ok(e) = Element::deserialize(&v) {
                return Some((id, guid, e, Vec::new()));
            }
            // What this version doesn't know of it, left out, as the whole read does.
            let mut bare = v.clone();
            let category = bare.as_object_mut().and_then(|o| o.remove("category"));
            let mut left = Vec::new();
            for p in lenient::element(category.as_ref().and_then(Value::as_str).unwrap_or(""), &bare) {
                lenient::remove(&mut v, &p);
                left.push(format!("/elements/{key}{p}"));
            }
            Some((id, guid, Element::deserialize(v).ok()?, left))
        };
        let mut items = Vec::with_capacity(raw.len());
        let mut left_out = Vec::new();
        if let Some(p) = budget.progress() {
            p.stage(ui_msg!("Reading elements"), raw.len() as u64);
        }
        // In batches, so the memory a read may take is checked as it goes, here, where the budget is.
        let mut unguided = false;
        for batch in raw.chunks(16_384) {
            budget.check()?;
            if let Some(p) = budget.progress() {
                p.step(batch.len() as u64);
            }
            let read: Option<Vec<Read>> = batch.par_iter().map(one).collect();
            let Some(read) = read else { return Ok(None) };
            for (id, guid, e, left) in read {
                unguided |= guid.is_none();
                items.push((id, guid.unwrap_or_default(), e));
                left_out.extend(left);
            }
        }
        drop(raw);
        // A file whose elements all have their GUIDs (every one since GUIDs) is put together at once; one without is the whole
        // read's, which gives each a GUID of its own.
        if unguided {
            return Ok(None);
        }
        let Some(elements) = crate::ids::Elements::of_read(items) else { return Ok(None) };
        let mut v = serde_json::Map::new();
        for (key, raw) in top {
            budget.check()?;
            v.insert(key, crate::memory::json(raw.get(), budget)?);
        }
        v.insert("elements".into(), Value::Object(serde_json::Map::new()));
        let mut v = Value::Object(v);
        if let Some(p) = budget.progress() {
            p.stage(ui_msg!("Bringing the project up to date"), 0);
        }
        let Ok(mut rest) = Model::read_rest(&mut v, left_out, budget) else { return Ok(None) };
        rest.0.elements = elements;
        Model::after_read(rest, budget).map(Some)
    }

    /// [`Model::read_within`] the way it always was: the whole file as JSON values, every element looked into.
    pub(crate) fn read_whole(text: &str, budget: &crate::memory::Budget) -> Result<(Model, Vec<String>), String> {
        use crate::lenient;
        use serde_json::Value;
        if let Some(p) = budget.progress() {
            p.stage(ui_msg!("Reading the project"), 0);
        }
        let mut v: Value = crate::memory::json(text, budget)?;
        let format = v.get("format").map_or(Some(0), Value::as_u64).ok_or("`format` must be a whole number")?;
        if format > u64::from(FORMAT) {
            return Err(format!(
                "it was saved by a newer BIMCraft (file format {format}; this one reads up to {FORMAT}): update BIMCraft to open it"
            ));
        }
        if format < 4 {
            pens_from_pixels(&mut v);
        }
        let mut left_out = Vec::new();
        // An element is an internally tagged enum, which serde reads whole: each is looked into as its category's struct.
        let mut elements = v.get_mut("elements").map_or(Value::Null, Value::take);
        if let Value::Object(es) = &mut elements {
            for (id, e) in es.iter_mut() {
                budget.check()?;
                let mut bare = e.clone();
                let category = bare.as_object_mut().and_then(|o| {
                    o.remove("guid");
                    o.remove("category")
                });
                for p in lenient::element(category.as_ref().and_then(Value::as_str).unwrap_or(""), &bare) {
                    lenient::remove(e, &p);
                    left_out.push(format!("/elements/{id}{p}"));
                }
            }
        }
        // Put back where it was (a file that isn't an object has none, and is refused below for what it is).
        if let Value::Object(o) = &mut v {
            o.insert("elements".into(), elements);
        }
        let read = Model::read_rest(&mut v, left_out, budget)?;
        Model::after_read(read, budget)
    }

    /// A model of what file `v` holds but its elements, kept as they are (the whole read's, or none, the elements being read on
    /// their own), with what is left out added to `left_out`.
    pub(super) fn read_rest(
        v: &mut serde_json::Value,
        mut left_out: Vec<String>,
        budget: &crate::memory::Budget,
    ) -> Result<(Model, Vec<String>), String> {
        use crate::lenient;
        use serde_json::Value;
        // A detail group's members are elements too, held by their type, and are looked into the same way.
        for key in ["detail_groups", "model_groups"] {
            let Some(Value::Object(groups)) = v.get_mut(key) else { continue };
            for (name, group) in groups.iter_mut() {
                let Some(Value::Array(members)) = group.get_mut("members") else { continue };
                for (i, member) in members.iter_mut().enumerate() {
                    let Some(e) = member.get_mut("element") else { continue };
                    let mut bare = e.clone();
                    let category = bare.as_object_mut().and_then(|o| o.remove("category"));
                    for p in lenient::element(category.as_ref().and_then(Value::as_str).unwrap_or(""), &bare) {
                        lenient::remove(e, &p);
                        left_out.push(format!("/{key}/{}/members/{i}/element{p}", lenient::escaped(name)));
                    }
                }
            }
        }
        if v.is_object() {
            let elements = v.get_mut("elements").map_or(Value::Null, Value::take);
            v["elements"] = Value::Object(serde_json::Map::new());
            let found = lenient::unknown::<Model>(v);
            for p in found {
                lenient::remove(v, &p);
                left_out.push(p);
            }
            v["elements"] = elements;
        }
        budget.check()?;
        let m: Model = serde_json::from_value(v.take()).map_err(|e| e.to_string())?;
        budget.check()?;
        Ok((m, left_out))
    }

    /// Each detail group with no members (of a file from before FORMAT 21) given its members, made from its type. A file whose
    /// groups and repeating details would place more than [`crate::groups::MAX_PLACED`] members in one view is refused, as 0.12
    /// refused it, before any is made; `budget` stops one that would make too many in all.
    pub(super) fn place_old_groups(&mut self, budget: &crate::memory::Budget) -> Result<(), String> {
        let placed: Vec<Id> =
            self.elements.iter().filter(|(_, e)| matches!(e, Element::DetailGroup(g) if g.members.is_empty())).map(|(id, _)| *id).collect();
        if placed.is_empty() {
            return Ok(());
        }
        // Counted first, as 0.12 drew them: a few bytes of a group would otherwise make its type's members whatever the view holds.
        let mut tally = BTreeMap::new();
        let size = |name: &str| self.detail_groups.get(name).map_or(0, |t| t.members.len());
        for (id, e) in self.elements.iter() {
            let (view, n) = match e {
                Element::DetailGroup(g) if g.members.is_empty() => (g.view, size(&g.type_name)),
                Element::DetailGroup(g) => (g.view, g.members.len()),
                Element::RepeatingDetail(r) => (r.view, size(&r.type_name).saturating_mul(r.count())),
                _ => continue,
            };
            placing(&format!("{} {id}", e.category()), &mut tally, view, n)?;
        }
        // Its type's members have their GUIDs, which its places in it are kept by: `names_from_file` gave them.
        for id in placed {
            budget.check()?;
            // One whose type is gone is said by the check.
            let _ = crate::groups::regenerate(self, id);
        }
        Ok(())
    }

    /// A model just read brought up to this version, with what can't stand in it left out.
    pub(super) fn after_read(
        (mut m, mut left_out): (Model, Vec<String>),
        budget: &crate::memory::Budget,
    ) -> Result<(Model, Vec<String>), String> {
        let was = m.format;
        m.migrate();
        m.names_from_file();
        // A detail group of a file of 20 had no members of its own, its type's being drawn in its place (FORMAT 21, with model
        // groups): its members are made, elements of its view where it drew them, once its type is named.
        if was <= 20 {
            m.place_old_groups(budget)?;
        }
        // A family's dimension measuring to something it hasn't is left out, as what this version can't read is: a file is
        // read kindly, and a command that would leave one is refused.
        for (name, f) in m.families.iter_mut() {
            let gone = f.dangling_dimensions();
            for i in gone.iter().rev() {
                f.dimensions.remove(*i);
                left_out.push(format!("/families/{}/dimensions/{i}", crate::lenient::escaped(name)));
            }
            // A pivot pinned to, or measured from, what the family hasn't: left out too (F7d).
            for g in f.dangling_pivots() {
                if let Some(i) = f.lines.iter().position(|l| l.guid == g) {
                    f.lines[i].pivot = None;
                    left_out.push(format!("/families/{}/lines/{i}/pivot", crate::lenient::escaped(name)));
                }
                if let Some(i) = f.planes.iter().position(|p| p.guid == g) {
                    f.planes[i].pivot = None;
                    left_out.push(format!("/families/{}/planes/{i}/pivot", crate::lenient::escaped(name)));
                }
            }
        }
        // A pin of an element this build left out (a newer one's kind) is dropped, and the rest of the file opens.
        m.pinned.retain(|g| m.elements.id(*g).is_some());
        // A family's instances placed against an origin that isn't its own (a file of a build that placed every family by its
        // datums, whose family had a plane marked as defining the origin) stay where they were drawn (O1).
        m.settle_origins(None);
        Ok((m, left_out))
    }

    /// The building code as #386's files held it (its name, its stair rules changed, its own codes), taken into
    /// [`Model::codes`]: the architectural code, the stairs' changes, and the own codes, each architectural.
    pub(super) fn codes_from_386(&mut self) {
        if self.building_code.is_none() && self.stair_rules.is_none() && self.building_codes.is_empty() {
            return;
        }
        let (code, rules, own) = (self.building_code.take(), self.stair_rules.take(), std::mem::take(&mut self.building_codes));
        let codes = &mut *self.codes;
        if let Some(code) = code {
            codes.architectural.code = Some(if code == "nbr" { "nbr-9050".into() } else { code });
        }
        for c in own {
            if !codes.own.iter().any(|o| o.code == c.code && o.discipline == c.discipline) {
                codes.own.push(c);
            }
        }
        if let Some(rules) = rules {
            // What #386 kept was every rule; the project's changes are those its code says otherwise.
            let base = crate::codes::layered(codes, crate::codes::Discipline::Architectural, "stairs").value;
            let changed: serde_json::Map<String, serde_json::Value> = rules
                .into_iter()
                .filter(|(k, v)| base.get(k).is_none_or(|b| b != v && b.as_f64().zip(v.as_f64()).is_none_or(|(x, y)| x != y)))
                .collect();
            if !changed.is_empty() {
                codes.architectural.changes.insert("stairs".into(), changed);
            }
        }
    }

    /// Brought up to [`FORMAT`]. From before pens, see [`pens_from_pixels`]. From before GUIDs: each element was given one as it was read, what points at an element
    /// (its id, then) points at its GUID, and the ids move up to six digits, by as much as takes the first to [`FIRST_ID`]
    /// (`1` is `100000`, `7` is `100006`).
    pub fn migrate(&mut self) {
        self.codes_from_386();
        // A material's patterns behind its foreground and its parameters need no step: a file without them has none. A file
        // may hold a value of a parameter it doesn't have, which is left out.
        crate::materials::tidy(self);
        // A material's `density` and `mass_per_m2` (FORMAT 21) need no step either: a file without them is weighed by the
        // density its name says it has, as the starter library weighs one.
        for (name, material) in self.materials.iter_mut() {
            if material.density == 0.0 && material.mass_per_m2 == 0.0 {
                let mass = crate::takeoff::density_of(name);
                (material.density, material.mass_per_m2) = (mass.density, mass.per_area);
            }
        }
        // A file from before #502 keeps a utility's or a country's changed method among the project's changes: into its layer.
        if crate::codes::WHOLE.iter().any(|(d, k)| self.codes.choice(*d).changes.contains_key(*k)) {
            self.codes.methods_into_layers();
        }
        if self.format < 1 {
            self.resolve();
            if self.elements.keys().next().is_some_and(|&first| first < FIRST_ID) {
                let shift = FIRST_ID - 1;
                let low: Vec<Id> = self.elements.keys().copied().filter(|&id| id < FIRST_ID).collect();
                match self.elements.renumbered(|id| if id < FIRST_ID { id + shift } else { id }) {
                    Some(es) => {
                        self.elements = es;
                        self.next_id = self.next_id.saturating_add(shift);
                    }
                    // Some of the ids it would take are taken: those get new ones.
                    None => {
                        for old in low {
                            if let (Some(e), Some(g)) = (self.elements.get(old).cloned(), self.elements.guid(old)) {
                                self.elements.remove(old);
                                let id = self.fresh_id();
                                let _ = self.elements.insert_as(id, g, e);
                            }
                        }
                    }
                }
            }
        }
        self.next_id = self.next_id.max(FIRST_ID);
        // 20 to 21 (tables, legends and note blocks on sheets and views, a category 20 doesn't know and would refuse) has no
        // step: a file of 21 holds none.
        // 20 to 21: a file from before stair types has none: it gets the ones a project starts with. Its stairs stay solid. The
        // rest of 21 (stairs along a path, spirals, sketches, multistorey, offsets, landing edges and turns, dimensions to a
        // stair's edge, its subcategories and plan display, the building code and its electrical methods) needs nothing of a
        // file of 20, which holds none.
        if self.types.stair.is_empty() {
            self.types.stair = stair_types();
        }
        // A file from before ramp types has none: it gets the ones a project starts with. Its ramps have none, and stay solid.
        if self.types.ramp.is_empty() {
            self.types.ramp = ramp_types();
        }
        // A file from before line styles leaves the patterns and styles out, so it has the English ones, whatever its
        // language: named in its language (a file that holds them has them by GUID, never equal to these).
        if self.language != Language::English
            && self.line_styles == lines::default_styles()
            && self.line_patterns == lines::default_patterns()
        {
            (self.line_styles, self.line_patterns) = (lines::styles(self.language), lines::patterns(self.language));
        }
        // A file from before grid types leaves them out, so it holds the English starter set, whatever its language.
        if self.language != Language::English && self.grid_types == crate::grids::default_types() {
            self.grid_types = crate::grids::types(self.language);
        }
        // 4 to 5 (scans, and the point clouds that place them) has no step: a file of 4 holds none of it, or holds it as 5 does.
        // 5 to 6 (detailing: lines, regions, groups, repeating details, line and fill styles) has none either: a file of 5 holds
        // none of it, so reading it as 6 changes nothing.
        // 6 to 7 (CAD drawings, and the imports that place them) has none either.
        // A material's `transparency` (added within 8) has no step: a file without it reads as opaque, as it was.
        // 7 to 8: a note's size is its text type's. A note of a size gets a type of it.
        self.typed_notes();
        // 8 to 9: freely ordered graphic line segments; existing dash/space/dot patterns need no conversion.
        // 9 to 10: a dimension may measure to a line's end (`point`) and run horizontal or vertical (`linear`), and has a
        // dimension type; one of 10 read by 9 would measure its points as lines. A dimension of 9 gets its kind's type.
        self.typed_dimensions();
        // 20 to 21: a grid has a type, and a project has grid types. A grid of 20 gets the default type, and a project
        // without grid types gets the starter set.
        self.typed_grids();
        // 10 to 11 (Swedish, Czech and French as a project's language) has no step: a file of 10 holds none of them.
        // 11 to 12 (German and Dutch as a project's language, a wall that bounds no rooms, a family's connectors) has no step either: a
        // file of 11 holds none. The electrical settings (voltages, distribution systems, wire types) have none within 11 or 12: a file
        // without them reads with the starter set, and one that has them is read by an older version with them left out.
        // 12 to 13 (a floor's or flat roof's shape, a variable layer, a spot slope) has none either: a file of 12 holds none.
        // 13 to 14 (the categories of family components, and the starter view templates) has no step: a file of 13 names
        // `component` for them all, which still does, and has the templates it was given: none, unless the user made them.
        // 14 to 15 (a roof's slope for each edge, a wall's top offset) has no step: the new fields default, to every edge at the
        // roof's `slope` and to a top at its level, which is what a file of 14 holds.
        // 15 to 16 (dimensions in 3D views, a category 15 doesn't know and would refuse; the locks Align leaves, which 15 would
        // read as dimensions of nothing) has no step: a file of 15 holds none.
        // 16 to 17 (multi-category schedules, Italian as a project's language) has none either: a file of 16 holds neither.
        // 17 to 18, for a type's steel section (`profile`), has none either: a file of 17 holds none, its types keeping the
        // plain rectangle or circle they had.
        // 17 to 18 (pipe, data and earthing connectors, a connector's place; title blocks of the project's own, with a
        // drawing area and a border of their own, their fields' values, and sheets with none; viewports that keep a scale
        // of their own; walls and runs that refuse to join; a dimension to the line across a column; sectional and roller
        // doors; property lines; pinned elements; an elevation's reference and mark; Polish or Vietnamese as a project's language; a
        // distribution board's `panel`; circuits, panel schedules and `demand_factors`) has none either: a file of 17's
        // connectors are a power or a switch one, each with its system, which 18 reads as they were; a file of 17 holds no
        // title blocks, its sheets keeping the built-in one, no `follow_scale`, so its viewports follow their views' scales
        // from then on, as one placed without a scale does, no `join`, which reads as joining, as it always did, none of
        // its dimensions measures `across`, none of its operations is a gate's, it holds no property line and names no
        // `propertyline` in its graphics or styles, nothing in it is pinned, its elevations have no reference and their
        // marks on their lines, its language isn't Polish or Vietnamese, none of its components has a `panel`, and it has no circuits,
        // panel schedules or `demand_factors`.
        // The Family Editor's part of 18, and what places its families, takes
        // one step, in this order (it leaves the rest of 18 alone: title blocks, `join` and `across` aren't a family's, and a
        // connector's `at` is in the family's axes, which the datums are whatever plane `defines_origin`, and it has no `host`
        // that 1 below would move).
        // 1. A form's `plane` becomes its `host`, a datum: `xy` Ref. Level and `yz` Center (Left/Right) as they were; `xz`
        //    Center (Front/Back), its `from` and `to` negated and swapped (a formula wrapped as `-(…)`), since it swept along
        //    +y and the datum's normal is -y, a revolve's angles as they were. Its `profile`, `circle` and `axis` become lines
        //    of its `sketch`, given their ids and GUIDs by the library's sync as any new part is, building the triangles they
        //    did. Reading the file does both, as it reads a command's shorthands (`Form`'s `FormIn`), whatever its format,
        //    and a family read without its datums is given them (`Family::planes`).
        // 2. Every family's datums are put first and its origin settled, whatever the file held (`Family::settle_planes`).
        // 3. A door's or a window's void cuts its wall wherever it reaches into it, whatever its place in the family's list,
        //    unless its `cuts` says `forms`. Before, only one that cut none of the solid forms listed before it cut the
        //    wall, in its own shape in place of the opening's rectangle (a rule only unreleased builds of the Family Editor
        //    had: 17 cut the wall with the opening's rectangle alone, and a file of 17 reads by it). Each void that rule didn't
        //    cut the wall with, though it reaches into it, says `forms`
        //    (`Family::pin_cuts`), so it cuts what it did. It runs after 2, as it did, the family flexed on its settled planes.
        //    A limit: one `cuts` is a void's for every type, and the old rule decided type by type. A void that overlapped a
        //    solid in any type, or by the default of an instance parameter that moves it, says `forms` for all of them, so a
        //    type whose void was clear of the solids and cut the wall with the old rule cuts it no more. That is the
        //    conservative side: the wall keeps the opening's rectangle, as 17 drew it, and one value per
        //    void can't hold both outcomes.
        // 18 to 19 (a schedule of sheets, the sheet list) has no step either: a file of 18 holds none.
        // The rest needs nothing of a file of 17, which holds none of it: an adaptive family and a component's
        // adaptive frames, a family parameter's group, shared GUID and reporting (each defaults to what a file of 17 means:
        // grouped by its kind, the family's own, set), Doors > Opening and Windows > Opening, the project's reference planes
        // and components hosted on them or on faces (a hosted component's `at` and `offset` are worked out from its host
        // whatever the file says), a family's dimensions of every kind, nested families, Blends and Sweeps (every form of 17
        // or 18 is an extrusion or a revolve, built as it was), pivots, and Visibility Settings (a part without them draws as it
        // did, `family::visibility`). An adaptive point's `"datum": "level" | "front_back" | "left_right"`, the name the
        // Family Editor's first adaptive points gave their work plane, is still read as the datum plane of the same frame
        // (`Host::World`'s `plane_or_datum`); a file of 17 holds no adaptive family, so it takes no part in this step.
        if self.format < 18 {
            self.families.values_mut().for_each(crate::family::Family::settle_planes);
            self.families.values_mut().for_each(crate::family::Family::pin_cuts);
        }
        // 20 to 21: a file of 20 or before has no toposolid type, the one a new toposolid is made of, which `default_type` names.
        if self.format < 21 {
            self.types.toposolid.entry("Generic - 300mm".into()).or_insert(FloorType {
                thickness: 300.0,
                layers: Vec::new(),
                framing: None,
            });
        }
        // 20 to 21 (a viewport's `angle`) has no step: a file of 20 holds no turned viewport, so each is at 0°.
        self.settle_hosts(None);
        // 19 to 20: rooms have types. A file of 19 has none, so its rooms are of the starter one, with no floor or ceiling.
        if self.types.room.is_empty() {
            self.types.room.insert(ROOM_TYPE.into(), RoomType::default());
        }
        // And a room's colour on plans is its type's: each room that had one of its own goes on a type of that colour.
        let coloured: Vec<(Id, String, [u8; 3])> = self
            .elements
            .iter()
            .filter_map(|(id, e)| match e {
                Element::Room(r) => Some((*id, r.type_name.clone(), r.colour?)),
                _ => None,
            })
            .collect();
        for (id, like, colour) in coloured {
            let name = self.coloured_room_type(&like, colour);
            if let Some(Element::Room(r)) = self.elements.get_mut(id) {
                (r.type_name, r.colour) = (name, None);
            }
        }
        // A column's `top_offset`, `attach_top` and `attach_base` (FORMAT 20 too) need nothing of a file of 19, which holds none: its
        // columns keep the top they had, at their top level or their height.
        // The project parameters' kinds and settings and `.bimparams` dictionaries (FORMAT 20, with the rooms) need nothing of
        // a file of 19, which holds none of them. The project's information does: a title value under one of its keys
        // (CLIENT, PROJECT_NUMBER, …) moves onto it, and a title block's field of such a key, which every title block has
        // now, goes, its project default kept on the information where that says nothing.
        if self.format < 20 {
            let keys: Vec<String> = self.title_values.keys().filter(|k| crate::project_info::field_of_key(k).is_some()).cloned().collect();
            for key in keys {
                if let (Some(v), Some(field)) = (self.title_values.remove(&key), crate::project_info::field_of_key(&key))
                    && !v.trim().is_empty()
                {
                    self.set_info(field, v);
                }
            }
            let mut defaults = Vec::new();
            for tb in self.title_blocks.values_mut() {
                tb.fields.retain(|f| match crate::project_info::field_of_key(&f.key) {
                    Some(field) => {
                        if f.scope == crate::titleblock::Scope::Project && !f.default.trim().is_empty() {
                            defaults.push((field, f.default.clone()));
                        }
                        false
                    }
                    None => true,
                });
            }
            for (field, v) in defaults {
                if self.project_info().and_then(|(_, i)| i.get(field)).unwrap_or("").is_empty() {
                    self.set_info(field, v);
                }
            }
        }
        // 20 to 21: a detail group's members are elements of its own. Its type names what its members are made of by name,
        // so they are made once the names are names again, after this (`Model::place_old_groups`, in `after_read`). Model
        // groups need nothing: a file of 20 has none.
        // 20 to 21: curtain walls, which 20 would read as solid walls. A file of 20 gets the starter panels, mullions and
        // corner mullions.
        if self.format < 21 {
            crate::curtain::starter_types(self);
            crate::curtain::corner_types(self);
        }
        // 20 to 21: classification tables and their bindings. A file of 20 holds none, so nothing to do.
        // 20 to 21: a PDF publishing entry's Creator and Producer. A file of 20 sets neither, so nothing to do.
        // 20 to 21: a component's `tilt`. A file of 20 needs nothing: its components all stand upright or on their plane.
        // 20 to 21: a view's underlay. It is a field that defaults to none, so a file of 20 needs nothing.
        // 20 to 21: a family's `placed_origin`, the origin its instances stand against. A file of 20 holds none, which is the datums,
        // so `settle_origins` on read makes it the family's origin and moves nothing: its instances stay where they were drawn.
        // 20 to 21: dimensions in sections and elevations. A file of 20 holds none, so nothing to do.
        // 20 to 21: dimensions measuring to a component's reference planes (`Face::Plane`, and a component's `centre` and
        // `across`), and to a linked model's elements (`Reference::link`). A file of 20 holds none, so nothing to do.
        // 20 to 21: the building codes. `codes_from_386` above takes a file's `building_code`, `stair_rules` and `building_codes` into
        // `codes`; a file of 20 holds none of them, so nothing to do.
        // 20 to 21 (framed walls and framing types) has no step: a file of 20 holds none.
        // 20 to 21 (framing members and their systems) has no step: a file of 20 holds none.
        // 20 to 21 (a framing system's `holes`) has no step: a file of 20 holds none, which is empty.
        // 20 to 21 (a shaft's `openings`) has no step: a file of 20 holds none, which is empty.
        // `near` (a section's or an elevation's near clip), also 24's, has no step: without it a view starts at its line, as it did.
        // 20 to 21 (north arrows) has no step: a file of 20 holds none.
        self.format = FORMAT;
    }

    /// The room type that is as type `like` and fills its rooms in `colour` on plans: one the project has, or one made,
    /// named after `like` and the colour (`Standard #D6E5D2`).
    pub fn coloured_room_type(&mut self, like: &str, colour: [u8; 3]) -> String {
        let want = RoomType { colour: Some(colour), ..self.types.room.get(like).cloned().unwrap_or_default() };
        if let Some((name, _)) = self.types.room.iter().find(|(_, t)| **t == want) {
            return name.clone();
        }
        let [r, g, b] = colour;
        let base = format!("{like} #{r:02X}{g:02X}{b:02X}");
        let free = |n: &String| !self.types.room.contains_key(n);
        let name = std::iter::once(base.clone()).chain((2..).map(|i| format!("{base} {i}"))).find(free).unwrap_or(base);
        self.types.room.insert(name.clone(), want);
        name
    }

    /// The colour a room is filled with on plans, its type's; none, no fill.
    pub fn room_colour(&self, r: &Room) -> Option<[u8; 3]> {
        self.types.room.get(&r.type_name).and_then(|t| t.colour)
    }

    /// Each dimension from before dimension types given the one its kind starts in.
    pub(super) fn typed_dimensions(&mut self) {
        let types = &self.dimension_types;
        let type_one = |d: &mut Dimension| {
            if d.type_name.is_empty() {
                d.type_name = crate::dims::default_type(types, d.kind).cloned().unwrap_or_default();
            }
        };
        for e in self.elements.values_mut() {
            if let Element::Dimension(d) = e {
                type_one(d);
            }
        }
        for g in self.detail_groups.values_mut() {
            for member in &mut g.members {
                if let Element::Dimension(d) = &mut member.element {
                    type_one(d);
                }
            }
        }
    }

    /// Each grid from before grid types given the type the project starts one in, and a project without grid types the
    /// starter set.
    pub(super) fn typed_grids(&mut self) {
        if self.grid_types.is_empty() {
            self.grid_types = crate::grids::types(self.language);
        }
        // A file from before grid types holds none of the grid line patterns either: those its starter types draw in are
        // added. Its `grid_types` are filled from the starter set on reading, so it is the format that tells it apart. One
        // of the same name stays as it is.
        if self.format < FORMAT {
            for (name, pattern) in crate::lines::grid_patterns(self.language) {
                self.line_patterns.entry(name).or_insert(pattern);
            }
        }
        let wanted = crate::grids::default_type(&self.grid_types, self.language).cloned().unwrap_or_default();
        for e in self.elements.values_mut() {
            if let Element::Grid(g) = e
                && g.type_name.is_empty()
            {
                g.type_name = wanted.clone();
            }
        }
    }

    /// Each note from before text types (a `size`, or no type) given a text type of its size.
    pub(super) fn typed_notes(&mut self) {
        let mut types = std::mem::take(&mut self.text_types);
        let mut type_one = |n: &mut Note| {
            if n.size.is_some() || n.type_name.is_empty() {
                n.type_name = crate::text::type_for_size(&mut types, n.size.take().unwrap_or(NOTE_SIZE));
            }
        };
        for e in self.elements.values_mut() {
            if let Element::Text(n) = e {
                type_one(n);
            }
        }
        for g in self.detail_groups.values_mut() {
            for member in &mut g.members {
                if let Element::Text(n) = &mut member.element {
                    type_one(n);
                }
            }
        }
        self.text_types = types;
    }

    /// What points at an element by its id (as a command gives a reference, or a file from before GUIDs held it) points at
    /// its GUID. An id no element has is left as it is, for [`Model::check`] to name.
    pub fn resolve(&mut self) {
        self.resolve_in(None);
    }

    /// [`Model::resolve`] of a model made from `before`, which passed [`Model::check`], so held no id for a GUID: only what
    /// changed since (what a command changed, what an undo brought back) can hold one.
    pub(crate) fn resolve_changed(&mut self, before: &Model) {
        let among = match self.elements.touched() {
            Some(touched) => Some(touched),
            None => match self.changed_since(before) {
                Changed::Ids(ids) => Some(ids),
                Changed::All => None,
            },
        };
        self.resolve_in(among);
    }

    pub(super) fn resolve_in(&mut self, among: Option<BTreeSet<Id>>) {
        let pending = |e: &Element| e.refs().iter().any(|g| g.pending().is_some());
        let ids: Vec<Id> = match among {
            Some(touched) => touched.into_iter().filter(|id| self.elements.get(*id).is_some_and(pending)).collect(),
            None => self.elements.iter().filter(|(_, e)| pending(e)).map(|(id, _)| *id).collect(),
        };
        for id in ids {
            let Some(mut e) = self.elements.get(id).cloned() else { continue };
            e.refs_mut(&mut |g| {
                if let Some(guid) = g.pending().and_then(|i| self.elements.guid(i)) {
                    *g = guid;
                }
            });
            self.elements.insert(id, e);
        }
    }

    /// The next id, taken: past every element's, since a hand-edited file can carry a stale `next_id`.
    pub fn fresh_id(&mut self) -> Id {
        let mut id = self.next_id.max(FIRST_ID).max(self.elements.keys().next_back().map_or(FIRST_ID, |k| k + 1));
        // The library counts down from the top: past an id of its, on.
        while self.library.taken(id) {
            id += 1;
        }
        self.next_id = id + 1;
        id
    }

    /// Where element `id`'s model pattern starts (its `pattern_origin`) once its pattern line `line` lies on `reference`:
    /// the origin moved across by the gap between the two, which must run the same way (plan mm, a line by its two ends).
    /// What Align on a pattern asks of the model; set the answer with `modify`. A filled region, a floor or a toposolid has
    /// a pattern to align; the error says what else is wrong.
    pub fn align_pattern(&self, id: Id, reference: (P2, P2), line: (P2, P2)) -> Result<P2, String> {
        let origin = match self.elements.get(id) {
            Some(Element::FilledRegion(r)) => r.pattern_origin,
            Some(Element::Floor(f)) => f.pattern_origin,
            Some(Element::Toposolid(t)) => t.pattern_origin,
            Some(e) => {
                return Err(format!("{} {id} has no model pattern to align; a filled region, a floor or a toposolid has", e.category()));
            }
            None => return Err(format!("no element {id}")),
        };
        if [reference, line].iter().any(|(a, b)| !(a.is_finite() && b.is_finite()) || a.dist(*b) < TOL) {
            return Err("align: a line of no length, or no number, can't be aligned to".into());
        }
        if !crate::geom::parallel(reference.0, reference.1, line.0, line.1) {
            return Err("align: the lines aren't parallel".into());
        }
        let across = (reference.1 - reference.0).unit().perp();
        Ok(crate::commands::micron(origin + across * (reference.0 - line.0).dot(across)))
    }

    /// Element `k` as messages name it: its id, or, when the project hasn't it, what `k` is.
    pub fn shown(&self, k: impl Key) -> String {
        self.elements.id(k).map_or_else(|| k.to_string(), |id| id.to_string())
    }

    /// Whether `a` and `b`, ids or GUIDs, are the same element of the project.
    pub fn same(&self, a: impl Key, b: impl Key) -> bool {
        self.elements.id(a).is_some_and(|a| self.elements.id(b) == Some(a))
    }

    /// The elements that point at element `k`, by id, as [`Element::refs`] gives what each points at: the doors and windows
    /// in a wall, the walls attached to a roof or a floor, the dimensions and tags on it.
    pub fn referring(&self, k: impl Key) -> Vec<Id> {
        let Some(g) = self.elements.guid(k) else { return Vec::new() };
        // What points at it, as the lookup keeps it, in the order of their ids.
        let found: Vec<Id> = self.lookup().referrers(&g).collect();
        #[cfg(test)]
        assert_eq!(
            found,
            self.elements.iter().filter(|(_, e)| e.refs().contains(&g)).map(|(id, _)| *id).collect::<Vec<_>>(),
            "what points at an element, from the lookup, isn't every element that does"
        );
        found
    }

    /// The GUID of the element `k` finds; the nil GUID, which is no element's, when there's none.
    pub fn guid(&self, k: impl Key) -> Guid {
        self.elements.guid(k).unwrap_or_default()
    }

    /// Whether element `k` is pinned where it is (`pin`), so a command that places, draws or deletes it refuses it.
    pub fn is_pinned(&self, k: impl Key) -> bool {
        self.pinned.contains(&self.guid(k))
    }

    pub fn level(&self, id: impl Key) -> Option<&Level> {
        match self.elements.get(id) {
            Some(Element::Level(l)) => Some(l),
            _ => None,
        }
    }

    pub fn wall(&self, id: impl Key) -> Option<&Wall> {
        match self.elements.get(id) {
            Some(Element::Wall(w)) => Some(w),
            _ => None,
        }
    }

    /// The framing type wall `w` is framed with: its type's ([`WallType::framing`]); none, it isn't framed.
    pub fn wall_framing(&self, w: &Wall) -> Option<&String> {
        self.types.wall.get(&w.type_name)?.framing.as_ref()
    }

    /// The framing type a floor is framed with: its own, else its type's. A sloped or shaped floor can't be framed, so its
    /// type's framing doesn't reach it.
    pub fn floor_framing<'a>(&'a self, f: &'a Floor) -> Option<&'a String> {
        if let Some(name) = &f.framing {
            return Some(name);
        }
        if f.slope != 0.0 || !f.shape.is_empty() {
            return None;
        }
        self.types.floor.get(&f.type_name)?.framing.as_ref()
    }

    /// The framing type a roof is framed with: its own, else its type's. A roof by extrusion can't be framed, so its type's
    /// framing doesn't reach it.
    pub fn roof_framing<'a>(&'a self, r: &'a Roof) -> Option<&'a String> {
        if let Some(name) = &r.framing {
            return Some(name);
        }
        if r.extrusion.is_some() {
            return None;
        }
        self.types.roof.get(&r.type_name)?.framing.as_ref()
    }

    /// The run `k` finds: a beam, a strip footing, a pipe... whatever its category.
    pub fn run_of(&self, k: impl Key) -> Option<&Run> {
        self.elements.get(k)?.run()
    }

    /// The element that `id` is hosted in or on: a door's or a window's wall, a component's face's element or its reference
    /// plane, a reinforcing bar's beam, column, footing or floor, a railing's stair or ramp. None for one that stands on its
    /// level or on nothing.
    pub fn host_of(&self, id: impl Key) -> Option<Id> {
        let host = match self.elements.get(id)? {
            Element::Door(o) | Element::Window(o) => o.host,
            Element::Component(c) => c.host.map(|h| h.host.guid())?,
            Element::Rebar(rb) => rb.host?,
            Element::Railing(r) => r.host?,
            Element::FramingMember(mb) => mb.host?,
            Element::FramingSystem(sys) => sys.host?,
            _ => return None,
        };
        self.elements.id(host)
    }

    /// The rectangle level `id` stretches over in plan, south-west corner then north-east: its
    /// extent, else [`Model::model_extent`].
    pub fn level_extent(&self, id: impl Key) -> Option<[P2; 2]> {
        Some(self.level(id)?.extent.unwrap_or_else(|| self.model_extent()))
    }

    /// The box round every solid and placed scan, its min and max corners; none in an empty project.
    pub fn model_box(&self) -> Option<([f64; 3], [f64; 3])> {
        // Kept with the model until what it is made of changes: it makes every solid.
        self.derived.model_box(self, || {
            let clouds = self.elements.iter().filter_map(|(id, _)| self.cloud_box(*id)).flat_map(|(lo, hi)| [lo, hi]);
            let pts = crate::view3d::solids(self).iter().flat_map(|s| s.corners()).chain(clouds).collect::<Vec<_>>();
            let first = *pts.first()?;
            Some(
                pts.iter().fold((first, first), |(lo, hi), p| {
                    (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i])))
                }),
            )
        })
    }

    /// What a level stretches over without an extent of its own: every solid, grid and CAD drawing in plan,
    /// [`LEVEL_PAST`] past them. Scans count only when those are absent (10 m each way of the origin in an empty project).
    pub fn model_extent(&self) -> [P2; 2] {
        self.model_extent_of(crate::view3d::solids(self).iter().flat_map(|s| s.corners()).map(|p| P2(p[0], p[1])))
    }

    /// [`Model::model_extent`], of `corners`, in plan: those of [`crate::view3d::solids`] of this model, or the points
    /// that may be farthest among them.
    pub(crate) fn model_extent_of(&self, corners: impl Iterator<Item = P2>) -> [P2; 2] {
        // The grids and drawings, in the order of their ids, from the lookup.
        let lookup = self.lookup();
        let others: BTreeSet<Id> = lookup.grids().chain(lookup.rare("cadimport")).collect();
        let mut pts = corners.chain(others.into_iter().flat_map(|id| match self.elements.get(id) {
            Some(Element::Grid(g)) => vec![g.start, g.end],
            Some(Element::CadImport(_)) => self.cad_box(id).map_or(Vec::new(), |b| b.to_vec()),
            _ => Vec::new(),
        }));
        // A site survey must not stretch a building's levels; a scan-only project still fits its scans.
        let first = pts.next();
        let scans = lookup
            .rare("pointcloud")
            .filter(|_| first.is_none())
            .filter_map(|id| self.cloud_box(id))
            .flat_map(|(lo, hi)| [P2(lo[0], lo[1]), P2(hi[0], hi[1])]);
        // Folded as they come, the first the start: no list of every corner of every mesh.
        let mut bounds: Option<(P2, P2)> = None;
        for q in first.into_iter().chain(pts).chain(scans) {
            bounds = Some(match bounds {
                None => (q, q),
                Some((lo, hi)) => (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1))),
            });
        }
        match bounds {
            Some((lo, hi)) => {
                [crate::commands::micron(lo - P2(LEVEL_PAST, LEVEL_PAST)), crate::commands::micron(hi + P2(LEVEL_PAST, LEVEL_PAST))]
            }
            None => [P2(-10_000.0, -10_000.0), P2(10_000.0, 10_000.0)],
        }
    }

    /// Level `level`'s extent with the end it shows at in section or elevation `view` dragged to
    /// `to` along its line (its far end with `far`, else its near one): the edge of the extent that
    /// end lies on (across the axis nearest the line's) moves as far as takes it there, leaving it
    /// at least 100 mm across.
    pub fn level_extent_along(&self, level: impl Key, view: impl Key, far: bool, to: f64) -> Option<[P2; 2]> {
        let v = self.section(view)?;
        let extent @ [lo, hi] = self.level_extent(level)?;
        let u = (v.end - v.start).unit();
        let along: Vec<f64> = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)].iter().map(|q| (*q - v.start).dot(u)).collect();
        let now = if far { along.iter().copied().fold(f64::MIN, f64::max) } else { along.iter().copied().fold(f64::MAX, f64::min) };
        let toward = if far { u } else { u * -1.0 };
        // The edge: west, east, south or north, as `geom::edge_grips` orders them; and how far along
        // the line a mm of it goes.
        let (k, rate) = match toward.0.abs() >= toward.1.abs() {
            true => (usize::from(toward.0 > 0.0), u.0),
            false => (2 + usize::from(toward.1 > 0.0), u.1),
        };
        let by = (to - now) / rate;
        if !by.is_finite() {
            return None;
        }
        let edge = match k {
            0 => P2(lo.0 + by, 0.0),
            1 => P2(hi.0 + by, 0.0),
            2 => P2(0.0, lo.1 + by),
            _ => P2(0.0, hi.1 + by),
        };
        let [a, b] = geom::move_edge(extent, k, edge);
        Some([crate::commands::micron(a), crate::commands::micron(b)])
    }

    /// Levels from lowest to highest.
    /// The levels, lowest first (of one height, by id). From the lookup when it is made for the elements as they are,
    /// else from every element.
    pub fn levels(&self) -> Vec<(Id, &Level)> {
        let level = |id: Id| match self.elements.get(id) {
            Some(Element::Level(l)) => Some((id, l)),
            _ => None,
        };
        let mut v: Vec<(Id, &Level)> = match self.derived.made(&self.elements) {
            Some(look) => look.levels().filter_map(level).collect(),
            None => self
                .elements
                .iter()
                .filter_map(|(&id, e)| match e {
                    Element::Level(l) => Some((id, l)),
                    _ => None,
                })
                .collect(),
        };
        v.sort_by(|a, b| a.1.elevation.total_cmp(&b.1.elevation));
        v
    }

    pub fn elevation(&self, level: impl Key) -> f64 {
        self.level(level).map_or(0.0, |l| l.elevation)
    }

    /// Where a placed scan's points are in the model, mm: each point about the scan's middle, turned by `angle` and moved to
    /// `at`, `offset` over its level.
    pub fn cloud_place(&self, pc: &PointCloud) -> impl Fn([f32; 3]) -> [f64; 3] + use<> {
        let (sin, cos) = pc.angle.to_radians().sin_cos();
        let (at, z) = (pc.at, self.elevation(pc.level) + pc.offset);
        move |p: [f32; 3]| {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            [at.0 + x * cos - y * sin, at.1 + x * sin + y * cos, z + f64::from(p[2])]
        }
    }

    /// The scans no point cloud places.
    pub fn unplaced_clouds(&self) -> Vec<String> {
        if self.clouds.is_empty() {
            return Vec::new();
        }
        let placed: BTreeSet<&str> =
            self.elements.values().filter_map(|e| if let Element::PointCloud(pc) = e { Some(pc.cloud.as_str()) } else { None }).collect();
        self.clouds.keys().filter(|n| !placed.contains(n.as_str())).cloned().collect()
    }
}
