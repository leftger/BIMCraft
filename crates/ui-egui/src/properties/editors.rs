#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// What else the one element the palette shows is tied to, each a link that selects it: a wall's doors and windows, the
    /// walls attached to a roof or a floor, the locked or equal dimensions that hold it. Its host and what it's attached to
    /// are links in its own rows (`Link`, `Attached`).
    pub(super) fn ties(&mut self, ui: &mut Ui, model: &Model, id: Id) {
        let Some(e) = model.elements.get(id) else { return };
        let referring = model.referring(id);
        let of = |categories: &[&str]| -> Vec<Id> {
            let keep = |r: &&Id| model.elements.get(**r).is_some_and(|x| categories.contains(&x.category()));
            referring.iter().filter(keep).copied().collect()
        };
        let openings = if matches!(e, Element::Wall(_)) { of(&["door", "window"]) } else { Vec::new() };
        let walls = if matches!(e, Element::Roof(_) | Element::Floor(_)) { of(&["wall"]) } else { Vec::new() };
        let rows = [(msg!("Openings"), openings), (msg!("Attached Walls"), walls), (msg!("Held by Dimensions"), model.held_by(id))];
        if rows.iter().all(|(_, links)| links.is_empty()) {
            return;
        }
        let group = msg!("Tied To");
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        let mut select = None;
        grid(ui, ("ties", id), |ui| {
            for (label, links) in rows.iter().filter(|(_, links)| !links.is_empty()) {
                ui.label(t(label));
                ui.vertical(|ui| {
                    for &other in links {
                        if link(ui, model, other) {
                            select = Some(other);
                        }
                    }
                });
                ui.end_row();
            }
        });
        if let Some(other) = select {
            self.selection = vec![other];
        }
    }

    /// A ramp's flights and landings from its foot as drawn: each flight's slope (its own to type, on a ramp drawn along
    /// a line: the flight grows or shrinks to climb what it did, what comes after moving with its end), length and rise,
    /// the one picked by Tab or a click first; and whether it is flipped.
    pub(super) fn ramp_flights(&mut self, ui: &mut Ui, model: &Model, id: Id) {
        let Some(Element::Ramp(r)) = model.elements.get(id) else { return };
        let group = msg!("Flights and Landings");
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        let pieces = bimcraft_core::ramps::pieces(model, r);
        let picked = self.canvas.ramp_part.filter(|(s, _)| *s == id).map(|(_, i)| i);
        let mut order: Vec<usize> = (0..pieces.len()).collect();
        if let Some(i) = picked.filter(|i| *i < pieces.len()) {
            order.retain(|j| *j != i);
            order.insert(0, i);
        }
        let units = model.units;
        let mut flipped = r.flipped;
        let mut change: Option<Value> = None;
        let mut failed = None;
        grid(ui, ("ramp-flights", id), |ui| {
            ui.label(t("Flipped")).on_hover_text(t("It climbs the other way: its top where its foot was drawn"));
            if ui.checkbox(&mut flipped, "").changed() {
                change = Some(json!({"id": id, "flipped": flipped}));
            }
            ui.end_row();
            // Its slope three ways, linked: what is typed in one sets them all, and every flight of a ramp drawn along a line.
            let sketched = !r.sketch.is_empty();
            for (u, label) in SLOPES {
                let name = ui.label(t(label)).on_hover_text(t("The ramp's slope: typed in any of the three, the others follow"));
                let now = u.show(r.slope);
                if sketched {
                    ui.label(t("By its sketch"));
                } else if let Some(typed) = self.field(ui, id, &format!("ramp-slope-{label}"), now.clone(), name.id, &now) {
                    match u.read(&typed).filter(|k| (1.0..=50.0).contains(k)) {
                        Some(k) if r.path.is_empty() => change = Some(json!({"id": id, "slope": k})),
                        Some(k) => {
                            let next = bimcraft_core::ramps::with_all_slopes(r, k);
                            change = Some(json!({"id": id, "slope": k, "path": next.path}));
                        }
                        None => failed = Some(tf("`{}` is not a slope from 1 to 50%", &[typed.trim()])),
                    }
                }
                ui.end_row();
            }
            let (mut flights, mut landings) = (0, 0);
            let names: Vec<String> = pieces
                .iter()
                .map(|p| {
                    if p.landing {
                        landings += 1;
                        tf("Landing {}", &[&landings.to_string()])
                    } else {
                        flights += 1;
                        tf("Flight {}", &[&flights.to_string()])
                    }
                })
                .collect();
            for i in order {
                let (Some(p), Some(name)) = (pieces.get(i), names.get(i)) else { continue };
                let label = RichText::new(name).strong();
                ui.label(if picked == Some(i) { label.color(pal().accent) } else { label });
                ui.end_row();
                ui.label(t("Length"));
                ui.label(units.length(p.length()));
                ui.end_row();
                if p.landing {
                    continue;
                }
                ui.label(t("Rise"));
                ui.label(units.length((p.z.1 - p.z.0).abs()));
                ui.end_row();
                for (u, label) in SLOPES {
                    let name = ui.label(t(label)).on_hover_text(t(
                        "How steep this flight is. On a ramp drawn along a line, type it in any of the three: the flight grows or shrinks to climb what it did",
                    ));
                    let now = u.show(p.slope());
                    match p.seg {
                        Some(seg) => {
                            if let Some(typed) = self.field(ui, id, &format!("ramp-{i}-{label}"), now.clone(), name.id, &now) {
                                match u.read(&typed).filter(|k| (1.0..=50.0).contains(k)) {
                                    Some(k) => {
                                        let next = bimcraft_core::ramps::with_slope(r, seg, k);
                                        change = Some(json!({"id": id, "path": next.path}));
                                    }
                                    None => failed = Some(tf("`{}` is not a slope from 1 to 50%", &[typed.trim()])),
                                }
                            }
                        }
                        None => {
                            ui.label(now);
                        }
                    }
                    ui.end_row();
                }
            }
        });
        if let Some(e) = failed {
            self.status = Status { text: e, error: true };
        } else if let Some(p) = change {
            self.run("modify", p);
        }
    }

    /// A stair drawn along a path, part by part from its foot: each flight and landing and how wide it is, the one picked
    /// on its own on the canvas first. A width typed is that part's own; empty, it is as wide as the stair.
    pub(super) fn stair_flights(&mut self, ui: &mut Ui, model: &Model, id: Id) {
        let Some(Element::Stair(st)) = model.elements.get(id) else { return };
        if st.path.is_empty() {
            return;
        }
        let group = msg!("Flights and Landings");
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        let parts = bimcraft_core::stairs::stair_parts(st);
        let picked = self.canvas.stair_part.filter(|(s, _)| *s == id).map(|(_, i)| i);
        // The one picked first, then the rest in order.
        let mut order: Vec<usize> = (0..parts.len()).collect();
        if let Some(i) = picked.filter(|i| *i < parts.len()) {
            order.retain(|j| *j != i);
            order.insert(0, i);
        }
        let units = model.units;
        let mut path = st.path.clone();
        let (mut changed, mut failed) = (false, None);
        grid(ui, ("stair-flights", id), |ui| {
            let (mut flights, mut landings) = (0, 0);
            let names: Vec<String> = parts
                .iter()
                .map(|p| {
                    if p.landing {
                        landings += 1;
                        tf("Landing {}", &[&landings.to_string()])
                    } else {
                        flights += 1;
                        tf("Flight {}", &[&flights.to_string()])
                    }
                })
                .collect();
            for i in order {
                let (Some(part), Some(name)) = (parts.get(i), names.get(i)) else { continue };
                let label = RichText::new(name).strong();
                ui.label(if picked == Some(i) { label.color(pal().accent) } else { label });
                ui.end_row();
                let own = path.get(part.segs.0).and_then(|s| s.width);
                let name = ui.label(t("Width")).on_hover_text(t("How wide this flight or landing is; empty for as wide as the stair"));
                let now = own.map_or(String::new(), |w| units.length(w));
                if let Some(typed) = self.field(ui, id, &format!("part-{i}-width"), now, name.id, &units.length(st.width)) {
                    let width = match (typed.trim().is_empty(), units.parse(&typed)) {
                        (true, _) => Some(None),
                        (_, Some(x)) if x > 0.0 => Some(Some(x)),
                        _ => {
                            failed = Some(tf("`{}` is not a length", &[typed.trim()]));
                            None
                        }
                    };
                    if let Some(w) = width {
                        for seg in path.iter_mut().take(part.segs.1 + 1).skip(part.segs.0) {
                            seg.width = w;
                        }
                        changed = true;
                    }
                }
                ui.end_row();
            }
        });
        if let Some(e) = failed {
            self.status = Status { text: e, error: true };
        } else if changed {
            self.run("modify", json!({"id": id, "path": path}));
        }
    }

    /// A stair's landings and turns, one after another going up: after how many risers, which way the next run goes,
    /// whether the turn is winders and how many, and how long the landing is. A landing is added (where the longest run
    /// is halved), taken away, or all of them placed as the building code asks.
    pub(super) fn stair_turns(&mut self, ui: &mut Ui, model: &Model, id: Id) {
        use bimcraft_core::model::Landing;
        let Some(Element::Stair(st)) = model.elements.get(id) else { return };
        // A stair drawn along a path, by hand or as a spiral has its landings in what was drawn.
        if !st.path.is_empty() || !st.sketch.is_empty() || st.spiral.is_some() {
            return;
        }
        let group = msg!("Landings and Turns");
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        const TURNS: [(f64, &str); 5] =
            [(0.0, "Straight On"), (90.0, "Left"), (-90.0, "Right"), (180.0, "Back, to the Left"), (-180.0, "Back, to the Right")];
        let (n, each, _) = model.flight(st);
        let rules = model.stair_rules();
        let units = model.units;
        let mut landings = st.landings.clone();
        let mut changed = false;
        let mut failed = None;
        grid(ui, ("stair-turns", id), |ui| {
            let mut gone = None;
            for (i, l) in landings.iter_mut().enumerate() {
                let nth = (i + 1).to_string();
                ui.label(RichText::new(tf("Turn {}", &[&nth])).strong());
                if ui.small_button(t("Remove")).on_hover_text(t("Take this landing away: the runs on its two sides become one")).clicked() {
                    gone = Some(i);
                }
                ui.end_row();

                let name = ui.label(t("After Risers"));
                if let Some(typed) = self.field(ui, id, &format!("landing-{i}-at"), l.at.to_string(), name.id, "") {
                    match number(&typed) {
                        Some(x) => (l.at, changed) = (x.round(), true),
                        None => failed = Some(tf("`{}` is not a number", &[&typed])),
                    }
                }
                ui.end_row();

                let name = ui.label(t("Next Run Goes"));
                // A turn by an angle of its own reads as the angle, to the side it goes.
                let own = if l.turn > 0.0 {
                    tf("{}° to the Left", &[&l.turn.to_string()])
                } else {
                    tf("{}° to the Right", &[&(-l.turn).to_string()])
                };
                let now = TURNS.iter().find(|(a, _)| *a == l.turn).map_or(own, |(_, s)| t(s).to_string());
                let options: Vec<String> = TURNS.iter().map(|(_, s)| t(s).to_string()).collect();
                if let Some(picked) = combo(ui, (id, &format!("landing-{i}-turn")), name.id, &now, &options)
                    && let Some((a, _)) = TURNS.iter().find(|(_, s)| t(s) == picked)
                {
                    l.turn = *a;
                    if l.turn == 0.0 {
                        (l.winders, l.balance) = (0, 0);
                    }
                    changed = true;
                }
                ui.end_row();

                if l.turn != 0.0 && l.turn.abs() != 180.0 {
                    let name = ui.label(t("Turn Angle")).on_hover_text(t("Degrees, 5 to 135: to the left, or with a minus to the right"));
                    if let Some(typed) = self.field(ui, id, &format!("landing-{i}-angle"), l.turn.to_string(), name.id, "°") {
                        match number(typed.trim().trim_end_matches('°')) {
                            Some(x) => (l.turn, changed) = (x, true),
                            None => failed = Some(tf("`{}` is not a number", &[&typed])),
                        }
                    }
                    ui.end_row();
                }
                if l.turn != 0.0 {
                    let name = ui.label(t("Winders")).on_hover_text(t("How many winder treads the turn is made of; 0 turns on a landing"));
                    if let Some(typed) = self.field(ui, id, &format!("landing-{i}-winders"), l.winders.to_string(), name.id, "") {
                        match typed.trim().parse::<u32>() {
                            Ok(x) => {
                                (l.winders, changed) = (x, true);
                                if x == 0 {
                                    l.balance = 0;
                                }
                            }
                            Err(_) => failed = Some(tf("`{}` is not a number", &[&typed])),
                        }
                    }
                    ui.end_row();
                    if l.winders > 0 {
                        let name = ui.label(t("Balanced Treads")).on_hover_text(t(
                            "How many treads of the flight on each side the winders run into, so that none comes to a point; 0 fans them round the corner",
                        ));
                        if let Some(typed) = self.field(ui, id, &format!("landing-{i}-balance"), l.balance.to_string(), name.id, "") {
                            match typed.trim().parse::<u32>() {
                                Ok(x) => (l.balance, changed) = (x, true),
                                Err(_) => failed = Some(tf("`{}` is not a number", &[&typed])),
                            }
                        }
                        ui.end_row();
                    } else {
                        l.balance = 0;
                    }
                }
                if l.winders == 0 && matches!(l.turn.abs(), 0.0 | 90.0 | 180.0) {
                    let name = ui
                        .label(t("Next Run Width"))
                        .on_hover_text(t("How wide the run after this landing is; empty for as wide as the run before"));
                    let now = if l.width > 0.0 { units.length(l.width) } else { String::new() };
                    if let Some(typed) = self.field(ui, id, &format!("landing-{i}-width"), now, name.id, &units.length(st.width)) {
                        match (typed.trim().is_empty(), units.parse(&typed)) {
                            (true, _) => (l.width, changed) = (0.0, true),
                            (_, Some(x)) => (l.width, changed) = (x, true),
                            _ => failed = Some(tf("`{}` is not a length", &[typed.trim()])),
                        }
                    }
                    ui.end_row();
                } else {
                    l.width = 0.0;
                }
                if l.winders == 0 {
                    let name = ui
                        .label(t("Landing Length"))
                        .on_hover_text(t("Along the run that climbs onto it; empty for as deep as the stair is wide"));
                    let now = if l.length > 0.0 { units.length(l.length) } else { String::new() };
                    let hint = units.length(st.width);
                    if let Some(typed) = self.field(ui, id, &format!("landing-{i}-length"), now, name.id, &hint) {
                        match (typed.trim().is_empty(), units.parse(&typed)) {
                            (true, _) => (l.length, changed) = (0.0, true),
                            (_, Some(x)) => (l.length, changed) = (x, true),
                            _ => failed = Some(tf("`{}` is not a length", &[typed.trim()])),
                        }
                    }
                    ui.end_row();
                }
            }
            if let Some(i) = gone {
                landings.remove(i);
                changed = true;
            }
            // A landing more, where the longest run is halved.
            if wide_button(ui, t("Add Landing")).clicked() {
                let mut ends: Vec<(f64, f64)> = Vec::new();
                let mut from = 0.0;
                for l in &landings {
                    ends.push((from, l.at));
                    from = l.at + f64::from(l.wound());
                }
                ends.push((from, f64::from(n)));
                if let Some((a, b)) = ends.into_iter().max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0))) {
                    let at = ((a + b) / 2.0).round();
                    let length = rules.landing_length_for(st.width, each, st.tread);
                    let place = landings.iter().position(|l| l.at > at).unwrap_or(landings.len());
                    landings.insert(place, Landing { at, length, ..Landing::default() });
                    changed = true;
                }
            }
            // The landings the building code still asks of it, with the ones it has kept where they are.
            if wide_button(ui, t("Add Landings Due"))
                .on_hover_text(t(
                    "Adds the landings the building code asks where a flight is too long; the landings it has stay as they are",
                ))
                .clicked()
            {
                let locks = bimcraft_core::codes::Locks { risers: true, tread: true, width: true, landings: false };
                match bimcraft_core::codes::solve(model, st, locks).into_iter().find(|p| p.landings.len() > landings.len()) {
                    Some(p) => (landings, changed) = (p.landings, true),
                    None => failed = Some(t("No landing is due: every flight is within what the building code allows.").to_string()),
                }
            }
            ui.end_row();
        });
        if let Some(e) = failed {
            self.status = Status { text: e, error: true };
        } else if changed {
            self.run("modify", json!({"id": id, "landings": landings}));
        }
    }

    /// A text field that edits as the user types and commits once, when they press Enter or
    /// click away (Escape drops the edit): the text typed, if it changed.
    pub(crate) fn field(&mut self, ui: &mut Ui, id: Id, key: &str, current: String, label: UiId, hint: &str) -> Option<String> {
        let wid = ui.make_persistent_id(("field", id, key));
        let focused = ui.memory(|m| m.has_focus(wid));
        let mut typed = match &self.edit {
            Some((i, k, t)) if focused && *i == id && k == key => t.clone(),
            _ => current.clone(),
        };
        let r = ui.add(TextEdit::singleline(&mut typed).id(wid).desired_width(f32::INFINITY).hint_text(hint)).labelled_by(label);
        if r.has_focus() {
            self.edit = Some((id, key.to_string(), typed));
            return None;
        }
        if r.lost_focus() {
            self.edit = None;
            if typed != current && !ui.input(|i| i.key_pressed(Key::Escape)) {
                return Some(typed);
            }
        }
        None
    }

    /// The selected components' instance parameters, while they're of one family: as its
    /// parameters name them, lengths and numbers under Dimensions, materials under Materials and
    /// Finishes, yes or no under Other; what a formula works out, shown. An edit changes them all.
    pub(super) fn component_parameters(&mut self, ui: &mut Ui, model: &Model, ids: &[Id]) {
        let families: BTreeSet<&str> = ids.iter().filter_map(|id| model.elements.get(id)?.family().map(|(f, _)| f)).collect();
        let families: Vec<&str> = families.into_iter().collect();
        let (Some(&id), [name]) = (ids.first(), families.as_slice()) else { return };
        let Some(f) = model.families.get(*name).filter(|_| ids.iter().all(|i| model.elements.get(i).is_some_and(|e| e.family().is_some())))
        else {
            return;
        };
        let values: Vec<Value> = self.elements_json(model, ids).iter().map(|j| j["values"].clone()).collect();
        let shared = |k: &str| {
            let v = values.first().map_or(&Value::Null, |v| &v[k]);
            if values.iter().all(|x| &x[k] == v) { v.clone() } else { Value::Null }
        };
        let (units, materials): (Units, Vec<String>) = (model.units, model.materials.keys().cloned().collect());
        let fmt = Format::of(model, self.show_units);
        let mut change: Option<(String, Result<Value, String>)> = None;
        // Revit's groups, then the family's own headings.
        for g in Under::listed(f.parameters.iter().filter(|p| p.instance).map(|p| p.group())) {
            let params: Vec<_> = f.parameters.iter().filter(|p| p.instance && p.group() == g).collect();
            if params.is_empty() {
                continue;
            }
            // A heading of Revit's folds under its own name; one of the family's under a key kept for it.
            let group: &'static str = match &g {
                Under::Group(x) => x.label(),
                Under::Own(s) => self.collapse_key(s),
            };
            let open = !self.collapsed.contains(group);
            if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
                self.collapsed.insert(group);
            }
            if !open {
                continue;
            }
            Frame::new().inner_margin(Margin { left: 8, right: 0, top: 2, bottom: 6 }).show(ui, |ui| {
                Grid::new(("component", id, group)).num_columns(2).min_col_width(124.0).show(ui, |ui| {
                    for p in params {
                        let val = shared(&p.name);
                        let name = ui.label(&p.name);
                        let kind = match p.kind {
                            Holds::Length => Length,
                            Holds::Area => Mm2Shown,
                            Holds::Volume => Mm3Shown,
                            Holds::Angle => Angle,
                            _ => Number,
                        };
                        match p.kind {
                            // What a formula works out, or a reporting parameter reads: shown, not typed.
                            _ if p.formula.is_some() || p.reporting => {
                                ui.label(RichText::new(shown(kind, &val, &fmt)).color(pal().muted));
                            }
                            Holds::FamilyType => {
                                ui.label(RichText::new(val.as_str().unwrap_or_default()).color(pal().muted));
                            }
                            Holds::Text | Holds::Url => {
                                if let Some(typed) = self.field(ui, id, &p.name, val.as_str().unwrap_or_default().to_string(), name.id, "")
                                {
                                    change = Some((p.name.clone(), Ok(json!(typed))));
                                }
                            }
                            Holds::YesNo => {
                                let mut on = val.as_f64().is_some_and(|x| x != 0.0);
                                let r = ui.checkbox(&mut on, "");
                                r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, &p.name));
                                if r.labelled_by(name.id).changed() {
                                    change = Some((p.name.clone(), Ok(json!(on))));
                                }
                            }
                            Holds::Material => {
                                if let Some(m) = combo(ui, (id, &p.name), name.id, val.as_str().unwrap_or_default(), &materials) {
                                    change = Some((p.name.clone(), Ok(json!(m))));
                                }
                            }
                            Holds::Length | Holds::Number | Holds::Angle | Holds::Integer | Holds::Area | Holds::Volume => {
                                if let Some(typed) = self.field(ui, id, &p.name, shown(kind, &val, &fmt), name.id, "") {
                                    change = Some((p.name.clone(), parse(kind, &typed, units)));
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
            });
        }
        match change {
            Some((key, Ok(val))) => {
                self.run("modify", json!({"ids": ids, "params": {key: val}}));
            }
            Some((key, Err(e))) => self.status = Status { text: format!("{key}: {e}"), error: true },
            None => {}
        }
    }

    /// A distribution board's electrical data, in a group of its own: its distribution system, its mains and the single-pole
    /// breakers it takes, the board that supplies it and the ones it feeds. An edit goes through `panel`; a field emptied takes
    /// its value away.
    pub(super) fn panel_parameters(&mut self, ui: &mut Ui, model: &Model, ids: &[Id]) {
        let [id] = ids else { return };
        let Some((id, board)) = bimcraft_core::electrical::board(model, *id) else { return };
        let data = board.panel.clone().unwrap_or_default();
        let group = "Electrical";
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        const NONE: &str = "—";
        let systems: Vec<String> = std::iter::once(NONE.to_string()).chain(model.distribution_systems.keys().cloned()).collect();
        // The other boards, each by what names it: its id and its type.
        let boards: Vec<(Id, String)> = model
            .elements
            .iter()
            .filter_map(|(i, _)| bimcraft_core::electrical::board(model, *i))
            .filter(|(i, _)| *i != id)
            .map(|(i, c)| (i, format!("{i} {}", c.type_name)))
            .collect();
        let upstream = data.supply_from.and_then(|g| model.elements.id(g));
        let supplier = upstream.and_then(|u| boards.iter().find(|(i, _)| *i == u)).map_or_else(|| NONE.to_string(), |(_, n)| n.clone());
        let supplies: Vec<String> = std::iter::once(NONE.to_string()).chain(boards.iter().map(|(_, n)| n.clone())).collect();
        let feeds: Vec<String> = model.panel_feeds(id).iter().map(Id::to_string).collect();
        let mut change: Option<(&str, Value)> = None;
        Frame::new().inner_margin(Margin { left: 8, right: 0, top: 2, bottom: 6 }).show(ui, |ui| {
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            Grid::new(("panel-parameters", id)).num_columns(2).striped(true).min_col_width(half).max_col_width(half).show(ui, |ui| {
                let label = ui.label(t("Distribution System"));
                let now = data.distribution.clone().unwrap_or_else(|| NONE.to_string());
                if let Some(picked) = combo(ui, (id, "distribution"), label.id, &now, &systems) {
                    change = Some(("distribution", json!(if picked == NONE { String::new() } else { picked })));
                }
                ui.end_row();
                let label = ui.label(t("Mains"));
                let now = data.mains.map_or_else(String::new, |a| format!("{a}"));
                if let Some(typed) = self.field(ui, id, "mains", now, label.id, "A") {
                    match typed.trim().replace(',', ".").parse::<f64>() {
                        _ if typed.trim().is_empty() => change = Some(("mains", json!(""))),
                        Ok(a) => change = Some(("mains", json!(a))),
                        Err(_) => {
                            self.status = Status { text: tf("{}: `{}` is not a number of amperes", &[t("Mains"), &typed]), error: true }
                        }
                    }
                }
                ui.end_row();
                let label = ui.label(t("Max #1 Pole Breakers"));
                let now = data.slots.map_or_else(String::new, |n| n.to_string());
                if let Some(typed) = self.field(ui, id, "slots", now, label.id, "") {
                    match typed.trim().parse::<u32>() {
                        _ if typed.trim().is_empty() => change = Some(("slots", json!(""))),
                        Ok(n) => change = Some(("slots", json!(n))),
                        Err(_) => {
                            self.status =
                                Status { text: tf("{}: `{}` is not a whole number", &[t("Max #1 Pole Breakers"), &typed]), error: true }
                        }
                    }
                }
                ui.end_row();
                let label = ui.label(t("Supply From"));
                if let Some(picked) = combo(ui, (id, "supply_from"), label.id, &supplier, &supplies) {
                    let id_of = boards.iter().find(|(_, n)| *n == picked).map(|(i, _)| json!(i));
                    change = Some(("supply_from", id_of.unwrap_or_else(|| json!(""))));
                }
                ui.end_row();
                if !feeds.is_empty() {
                    ui.label(t("Supplies"));
                    ui.label(feeds.join(", "));
                    ui.end_row();
                }
            });
        });
        if let Some((key, value)) = change {
            self.run("panel", json!({"id": id, key: value}));
        }
    }

    /// A selected circuit's parameters, edited through `circuit`: its number, breaker, poles, voltage and demand factor, with what
    /// it loads (worked out from its devices) shown.
    pub(super) fn circuit_parameters(&mut self, ui: &mut Ui, model: &Model, ids: &[Id]) {
        let [id] = ids else { return };
        let Some(Element::Circuit(c)) = model.elements.get(id) else { return };
        let group = "Electrical";
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        const NONE: &str = "—";
        let id = *id;
        let panel = model.elements.id(c.panel);
        let board = panel.map_or_else(String::new, |b| b.to_string());
        let there: Vec<String> = panel
            .and_then(|b| bimcraft_core::electrical::board(model, b))
            .and_then(|(_, b)| b.panel.as_ref()?.distribution.as_ref().and_then(|n| model.distribution_systems.get(n)))
            .map(|s| s.voltage_names().cloned().collect())
            .unwrap_or_default();
        let voltages: Vec<String> = std::iter::once(NONE.to_string()).chain(there).collect();
        let totals = bimcraft_core::electrical::circuit_totals(model, c);
        let load = totals.as_ref().map_or_else(String::new, |x| format!("{} VA", text(&json!(x.installed_va))));
        let current = totals.as_ref().map_or_else(String::new, |x| format!("{} A", text(&json!(x.current_a))));
        let devices: Vec<String> = c.devices.iter().filter_map(|g| model.elements.id(*g)).map(|d| d.to_string()).collect();
        let mut change: Option<(&str, Value)> = None;
        Frame::new().inner_margin(Margin { left: 8, right: 0, top: 2, bottom: 6 }).show(ui, |ui| {
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            Grid::new(("circuit-parameters", id)).num_columns(2).striped(true).min_col_width(half).max_col_width(half).show(ui, |ui| {
                let label = ui.label(t("Circuit Number"));
                if let Some(typed) = self.field(ui, id, "number", c.number.to_string(), label.id, "") {
                    match typed.trim().parse::<u32>() {
                        Ok(n) => change = Some(("number", json!(n))),
                        Err(_) => {
                            self.status = Status { text: tf("{}: `{}` is not a whole number", &[t("Circuit Number"), &typed]), error: true }
                        }
                    }
                }
                ui.end_row();
                let label = ui.label(t("Name"));
                if let Some(typed) = self.field(ui, id, "name", c.name.clone(), label.id, "") {
                    change = Some(("name", json!(typed.trim())));
                }
                ui.end_row();
                let label = ui.label(t("Rating"));
                if let Some(typed) = self.field(ui, id, "rating", text(&json!(c.rating_a)), label.id, "A") {
                    match number(&typed.replace(',', ".")) {
                        Some(a) => change = Some(("rating", json!(a))),
                        None => {
                            self.status = Status { text: tf("{}: `{}` is not a number of amperes", &[t("Rating"), &typed]), error: true }
                        }
                    }
                }
                ui.end_row();
                let label = ui.label(t("Number of Poles"));
                if let Some(typed) = self.field(ui, id, "poles", c.poles.to_string(), label.id, "") {
                    match typed.trim().parse::<u8>() {
                        Ok(n) => change = Some(("poles", json!(n))),
                        Err(_) => {
                            self.status =
                                Status { text: tf("{}: `{}` is not a whole number", &[t("Number of Poles"), &typed]), error: true }
                        }
                    }
                }
                ui.end_row();
                let label = ui.label(t("Voltage"));
                let now = c.voltage.clone().unwrap_or_else(|| NONE.to_string());
                if let Some(picked) = combo(ui, (id, "voltage"), label.id, &now, &voltages) {
                    change = Some(("voltage", json!(if picked == NONE { String::new() } else { picked })));
                }
                ui.end_row();
                let label = ui.label(t("Classification"));
                if let Some(typed) = self.field(ui, id, "classification", c.classification.clone(), label.id, "") {
                    change = Some(("classification", json!(typed.trim())));
                }
                ui.end_row();
                let label = ui.label(t("Demand Factor"));
                if let Some(typed) = self.field(ui, id, "demand_factor", text(&json!(c.demand_factor)), label.id, "") {
                    match number(&typed.replace(',', ".")) {
                        Some(f) => change = Some(("demand_factor", json!(f))),
                        None => self.status = Status { text: tf("{}: `{}` is not a number", &[t("Demand Factor"), &typed]), error: true },
                    }
                }
                ui.end_row();
                for (name, value) in [
                    (t("Panel"), board),
                    (t("Load"), load),
                    (t("Current"), current),
                    (t("Devices"), if devices.is_empty() { t("None").to_string() } else { devices.join(", ") }),
                ] {
                    ui.label(name);
                    ui.label(value);
                    ui.end_row();
                }
            });
        });
        if let Some((key, value)) = change {
            self.run("circuit", json!({"id": id, key: value}));
        }
    }

    /// The selected elements' values of the project's parameters for their category, in a group of
    /// their own: a field for each, a checkbox for yes or no. An edit sets them all; emptied, a
    /// field takes their values away. Of a group's members held to their type (`held`), only those
    /// that vary by group instance are set here; the rest are shown, as their group type has them.
    pub(super) fn project_parameters(&mut self, ui: &mut Ui, model: &Model, ids: &[Id], held: bool) {
        let cats: BTreeSet<&str> = ids.iter().filter_map(|id| model.elements.get(id)).map(Element::category).collect();
        let (Some(&id), Some(&cat)) = (ids.first(), cats.first()) else { return };
        // Blank across a selection may be values that differ, not none.
        let value = |name: &str| -> Value {
            let of = |i: &Id| model.elements.get(i).and_then(Element::params).and_then(|p| p.get(name)).cloned().unwrap_or(Value::Null);
            let first = of(&id);
            if ids.iter().all(|i| of(i) == first) { first } else { Value::Null }
        };
        // Each group, its own name or Project Parameters. A type parameter's value is in Type Properties, and one a family has
        // tied to it is the family's, above.
        let familys = |n: &str| {
            ids.iter().any(|i| {
                let family = model.elements.get(i).and_then(Element::family).and_then(|(f, _)| model.families.get(f));
                family.is_some_and(|f| f.parameters.iter().any(|q| q.name == n))
            })
        };
        let mut groups: BTreeMap<&str, Vec<(&String, &ProjectParameter)>> = BTreeMap::new();
        for (n, p) in &model.parameters {
            if cats.len() == 1 && p.categories.iter().any(|c| c == cat) && p.scope == Scope::Instance && !familys(n) {
                groups.entry(p.group.as_ref().map_or("Project Parameters", |u| u.label())).or_default().push((n, p));
            }
        }
        let units = model.units;
        let f = Format::of(model, self.show_units);
        for (group, params) in groups {
            let key: &'static str = if group == "Project Parameters" { "Project Parameters" } else { self.collapse_key(group) };
            let open = !self.collapsed.contains(key);
            if group_header(ui, t(group), open) && !self.collapsed.remove(key) {
                self.collapsed.insert(key);
            }
            if !open {
                continue;
            }
            let mut change: Option<(String, Result<Value, String>)> = None;
            grid(ui, ("project-parameters", id, group), |ui| {
                for &(name, p) in &params {
                    let val = value(name);
                    // Its group type's, for a held member: greyed, name and value.
                    let theirs = held && !p.vary_by_group;
                    let label = ui.add_enabled(!theirs, egui::Label::new(name.as_str()));
                    let label = if p.description.is_empty() { label } else { label.on_hover_text(&p.description) };
                    if p.read_only {
                        // Shown, and changed only by a command.
                        ui.add_enabled(false, egui::Label::new(value_shown(p.kind, &val, &f)));
                        ui.end_row();
                        continue;
                    }
                    if theirs {
                        // Its group type's: changed in Edit Group.
                        ui.add_enabled(false, egui::Label::new(value_shown(p.kind, &val, &f)))
                            .on_disabled_hover_text(t("Aligned per group type: change it in Edit Group."));
                        ui.end_row();
                        continue;
                    }
                    let field = match p.kind {
                        ParameterKind::YesNo => {
                            let mut on = val.as_bool().unwrap_or(false);
                            let r = ui.checkbox(&mut on, "");
                            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, name.as_str()));
                            if r.labelled_by(label.id).changed() {
                                change = Some((name.to_string(), Ok(json!(on))));
                            }
                            ui.end_row();
                            continue;
                        }
                        ParameterKind::Area => {
                            if let Some(typed) = self.field(ui, id, &format!("params.{name}"), area_shown(&val, &f), label.id, "") {
                                let v = if typed.trim().is_empty() { Ok(Value::Null) } else { area_parsed(&typed, units) };
                                change = Some((name.to_string(), v));
                            }
                            ui.end_row();
                            continue;
                        }
                        ParameterKind::Length => Length,
                        ParameterKind::Volume => VolumeShown,
                        ParameterKind::Angle => Angle,
                        ParameterKind::Number | ParameterKind::Integer => Number,
                        ParameterKind::Text => Text,
                    };
                    if let Some(typed) = self.field(ui, id, &format!("params.{name}"), shown(field, &val, &f), label.id, "") {
                        let v = if typed.trim().is_empty() { Ok(Value::Null) } else { parse(field, &typed, units) };
                        change = Some((name.to_string(), v));
                    }
                    ui.end_row();
                }
            });
            match change {
                Some((name, Ok(v))) => {
                    self.run("modify", json!({"ids": ids, "params": {name: v}}));
                }
                Some((name, Err(e))) => self.status = Status { text: format!("{name}: {e}"), error: true },
                None => {}
            }
        }
    }

    /// The quick turns of a viewport on its sheet: 0°, 90°, 180° and 270°, each one `modify` and one Undo.
    pub(super) fn viewport_rotation(&mut self, ui: &mut Ui, model: &Model, ids: &[Id]) {
        if ids.is_empty() || !ids.iter().all(|id| matches!(model.elements.get(*id), Some(Element::Viewport(_)))) {
            return;
        }
        let angles: Vec<f64> = ids
            .iter()
            .filter_map(|id| match model.elements.get(*id) {
                Some(Element::Viewport(v)) => Some(v.angle),
                _ => None,
            })
            .collect();
        let same = angles.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-9);
        let current = same.then(|| angles[0]);
        ui.horizontal(|ui| {
            for angle in [0.0, 90.0, 180.0, 270.0] {
                let on = current.is_some_and(|now| (now - angle).abs() < 1e-9);
                let r = ui.selectable_label(on, format!("{angle:.0}°")).on_hover_text(t("Rotation"));
                if r.clicked() && !on {
                    self.run("modify", json!({"ids": ids, "angle": angle}));
                }
            }
        });
    }

    /// A sheet's title block, as Revit's palette has a sheet's: which one it's drawn with (the built-in one, none at all, or
    /// one of the project's), and its values of that one's sheet fields; Edit Title Blocks… and the project's values a click
    /// away.
    pub(super) fn sheet_title_block(&mut self, ui: &mut Ui, model: &Model, ids: &[Id]) {
        let &[id] = ids else { return };
        let Some(sheet) = model.sheet(id) else { return };
        let group = "Title Block";
        let open = !self.collapsed.contains(group);
        if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
            self.collapsed.insert(group);
        }
        if !open {
            return;
        }
        let (built_in, none) = (t("Built-in"), t("None"));
        let mut chosen = sheet.title_block.clone();
        let mut change: Option<Value> = None;
        let tb = model.title_block_of(sheet).map(|(_, t)| t);
        // Named by none, a sheet takes the title block that lists its paper, else the built-in one.
        let automatic = match model.title_block_of(sheet) {
            Some((n, _)) if sheet.title_block.is_empty() => tf("{} (by paper size)", &[n]),
            _ => built_in.to_string(),
        };
        let values = bimcraft_core::sheet::title_values(model, id);
        // Every parameter the stamp prints: its own fields, then the automatic ones its texts name. A sheet gives any
        // of them its value; an empty one shows what the project or the sheet already says.
        let defined: BTreeSet<String> = tb.iter().flat_map(|t| t.fields.iter()).map(|f| f.key.to_ascii_uppercase()).collect();
        let mut auto_keys = Vec::new();
        if let Some(t) = tb {
            for key in t.texts.iter().flat_map(|text| bimcraft_core::titleblock::keys_in(&text.text)) {
                if bimcraft_core::titleblock::is_auto(&key) && !defined.contains(&key) && !auto_keys.contains(&key) {
                    auto_keys.push(key);
                }
            }
        }
        grid(ui, ("sheet-title-block", id), |ui| {
            let label = ui.label(t("Title Block"));
            let shown = match chosen.as_str() {
                "" => automatic.clone(),
                bimcraft_core::titleblock::NONE => none.to_string(),
                _ => chosen.clone(),
            };
            let r =
                ComboBox::from_id_salt(("sheet-title-block-pick", id)).selected_text(shown).width(ui.available_width()).show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, String::new(), automatic.clone());
                    // No border, title box or folding marks, for one drawn on the sheet itself.
                    ui.selectable_value(&mut chosen, bimcraft_core::titleblock::NONE.to_string(), none);
                    for n in model.title_blocks.keys() {
                        ui.selectable_value(&mut chosen, n.clone(), n);
                    }
                });
            r.response.labelled_by(label.id);
            ui.end_row();
            for f in tb.iter().flat_map(|tb| tb.fields.iter()).filter(|f| f.scope == bimcraft_core::titleblock::Scope::Sheet) {
                let key = f.key.to_ascii_uppercase();
                let label = ui.label(f.shown());
                let current = sheet.fields.get(&key).cloned().unwrap_or_default();
                let hint = values.get(&key).filter(|_| current.is_empty()).cloned().unwrap_or_default();
                if let Some(typed) = self.field(ui, id, &format!("title.{key}"), current, label.id, &hint) {
                    let v = if typed.trim().is_empty() { Value::Null } else { json!(typed) };
                    change = Some(json!({"id": id, "fields": {key: v}}));
                }
                ui.end_row();
            }
            for key in &auto_keys {
                let label = ui.label(auto_field_label(key));
                let current = sheet.fields.get(key).cloned().unwrap_or_default();
                let hint = values.get(key).filter(|_| current.is_empty()).cloned().unwrap_or_default();
                if let Some(typed) = self.field(ui, id, &format!("title.{key}"), current, label.id, &hint) {
                    let v = if typed.trim().is_empty() { Value::Null } else { json!(typed) };
                    change = Some(json!({"id": id, "fields": {key: v}}));
                }
                ui.end_row();
            }
        });
        if chosen != sheet.title_block {
            change = Some(json!({"id": id, "title_block": chosen}));
        }
        if let Some(p) = change {
            self.run("modify", p);
        }
        ui.horizontal(|ui| {
            let name = model.title_block_of(sheet).map(|(n, _)| n.to_string());
            if ui.button(t("Edit Title Blocks…")).clicked() {
                self.open_title_blocks(name.as_deref());
            }
        });
    }

    /// The name a group of a project's or a family's own keeps its folding under.
    pub(super) fn collapse_key(&mut self, group: &str) -> &'static str {
        if let Some(k) = self.collapse_keys.iter().find(|k| **k == group) {
            return k;
        }
        let k: &'static str = Box::leak(group.to_string().into_boxed_str());
        self.collapse_keys.push(k);
        k
    }

    /// A schedule view's own parameters, as Revit's palette has them: its name and category, and
    /// its fields, filters and sorting, each Edit… opening Schedule Properties on its tab.
    pub(super) fn schedule_parameters(&mut self, ui: &mut Ui) {
        let Some((made, sc)) = self.shown_schedule() else { return };
        let mut open = None;
        let mut rename = None;
        for group in ["Identity Data", "Other"] {
            let unfolded = !self.collapsed.contains(group);
            if group_header(ui, t(group), unfolded) && !self.collapsed.remove(group) {
                self.collapsed.insert(group);
            }
            if !unfolded {
                continue;
            }
            grid(ui, ("schedule-properties", group), |ui| {
                if group == "Identity Data" {
                    let label = ui.label(t("View Name"));
                    match made {
                        Some(id) => {
                            if let Some(typed) = self.field(ui, id, "name", sc.name.clone(), label.id, "") {
                                rename = Some((id, typed));
                            }
                        }
                        // Every project's, as it is: named as the project's once it's changed.
                        None => {
                            ui.label(RichText::new(&sc.name).color(pal().muted));
                        }
                    }
                    ui.end_row();
                    return;
                }
                ui.label(t("Category"));
                ui.label(RichText::new(lang::category(&sc.of, true)).color(pal().muted));
                ui.end_row();
                for (tab, label) in SCHEDULE_TABS.iter().enumerate() {
                    ui.label(t(label));
                    let r = wide_button(ui, t("Edit…"));
                    // Named for what it edits, for screen readers.
                    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tf("Edit {}", &[t(label)])));
                    if r.clicked() {
                        open = Some(tab);
                    }
                    ui.end_row();
                }
            });
        }
        // Named otherwise, one every project has is just the project's: its tab follows it.
        if let Some((id, name)) = rename
            && self.run("modify", json!({"id": id, "name": name.trim()})).is_some()
            && let Sheet::Schedule(_) = self.sheet
            && schedule::builtin(Some(name.trim()), None).is_none()
        {
            let was = self.sheet;
            self.views.iter_mut().filter(|v| **v == was).for_each(|v| *v = Sheet::Table(id));
            self.floating.iter_mut().filter(|f| f.sheet == was).for_each(|f| f.sheet = Sheet::Table(id));
            self.sheet = Sheet::Table(id);
        }
        if let Some(tab) = open {
            self.schedule_dialog = Some(ScheduleDialog { tab, ..ScheduleDialog::default() });
        }
    }

    /// The Type Properties dialog, while it's open: the type's parameters, Duplicate, and OK,
    /// Cancel and Apply. Changing a type changes every element of it.
    pub(crate) fn type_properties(&mut self, ctx: &Context) {
        let Some(mut d) = self.type_dialog.take() else { return };
        let model = Arc::clone(&self.session.model);
        let names: Vec<String> = model.type_names(d.category).into_iter().map(String::from).collect();
        let (mut ok, mut cancel, mut apply, mut asked) = (false, false, false, None);
        let mut edit_pattern = false;
        // A wall type's framing type, opened from beside its Framing: that type's dialog in place of this one.
        let mut edit_framing_type: Option<String> = None;
        // A framing type's dialog is wider: its picture stands beside the list.
        let side = if d.framing.is_some() { FRAMING_PICTURE + 16.0 } else { 0.0 };
        let title = match d.category {
            "framingsystem" => t("Framing System Type"),
            "framing" if d.back.is_some() => t("Framing Rule"),
            _ => t("Type Properties"),
        };
        let mut edit_railing = false;
        let r = Modal::new(UiId::new("type-properties"), title).width(crate::typeprops::WIDTH + side).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                let family = tf("System Family: {}", &[&lang::category(d.category, true)]);
                asked = typeprops::head(ui, "type", &family, &names, &d.name, &mut d.naming, true, true);
                let below = typeprops::foot_height(ui, d.error.is_some());
                let materials: Vec<String> = model.materials.keys().cloned().collect();
                let layered = LAYERED.contains(&d.category) && d.curtain.is_none();
                let round = d.shape.as_ref().is_some_and(|(round, _)| *round);
                // The groups in the order their first row comes; a run's roundness is a dimension, its material its own group.
                let mut groups: Vec<&str> = Vec::new();
                let extra = [
                    (layered || d.curtain.is_some() || d.system.is_some() || d.railing.is_some(), "Construction"),
                    (d.shape.is_some(), "Dimensions"),
                    (d.shape.is_some(), msg!("Materials and Finishes")),
                    (d.room.is_some(), ROOM_FINISHES),
                    (d.room.is_some(), GRAPHICS),
                    (d.framing.is_some(), "Sections"),
                    (d.railing.is_some(), GRAPHICS),
                ];
                let part = d.curtain_part();
                let framing = d.framing.as_ref().map_or(&[][..], |_| &FRAMING_GROUPS[..]);
                for g in
                    d.fields.iter().map(|f| f.0).chain(extra.iter().filter(|(on, _)| *on).map(|(_, g)| *g)).chain(framing.iter().copied())
                {
                    if !groups.contains(&g) {
                        groups.push(g);
                    }
                }
                // A stair type's sizes that do nothing as it is typed: greyed, with why.
                let monolithic = d.category == "stair"
                    && d.fields.iter().find(|f| f.1 == "waist").and_then(|f| model.units.parse(&f.3)).is_some_and(|w| w > 0.0);
                let slanted = d.stair.as_ref().is_some_and(|s| s.slanted());
                let unused = |key: &str| -> Option<&'static str> {
                    if d.category != "stair" {
                        return None;
                    }
                    match key {
                        "tread_thickness" | "riser_thickness" | "stringer_width" | "stringer_depth" | "carriage_width"
                        | "carriage_depth"
                            if monolithic =>
                        {
                            Some(msg!("Not used: a stair with a Monolithic Slab Thickness is one slab, with no treads, risers or stringers of their own"))
                        }
                        "nosing" if monolithic && !slanted => {
                            Some(msg!("Used by a monolithic stair only with the Slanted Riser profile, as how far the riser leans back"))
                        }
                        _ => None,
                    }
                };
                ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                ui.set_width((ui.available_width() - side).max(200.0));
                typeprops::table(ui, "type", below, |tb| {
                    // The rows the member picked in a framing type's picture is built by, lit.
                    if let Some(f) = &d.framing {
                        tb.light(f.lit(), f.seek);
                    }
                    // A stair type lays out its own table: the model, then the graphics.
                    if let Some(stair) = &mut d.stair {
                        stair.show(tb, &model, &mut d.fields);
                        return;
                    }
                    for g in groups {
                        tb.group(g);
                        for (_, key, label, typed, original) in d.fields.iter_mut().filter(|f| f.0 == g) {
                            // A round section has a diameter and no depth.
                            if round && *key == "depth" {
                                continue;
                            }
                            let label = t(if round && *key == "width" { "Diameter" } else { label });
                            match unused(key) {
                                Some(why) => {
                                    tb.row(label, |ui, l| {
                                        ui.add_enabled(false, TextEdit::singleline(typed).desired_width(ui.available_width()))
                                            .on_disabled_hover_text(t(why))
                                            .labelled_by(l)
                                    });
                                }
                                None => original.edited |= tb.text_changed(label, typed, if *key == "rotation" { "°" } else { model.units.name() }, ""),
                            }
                        }
                        if g == "Dimensions"
                            && let Some(on) = &mut d.auto_rotation
                        {
                            tb.check(t(msg!("Auto Rotation")), on);
                        }
                        match (g, &mut d.shape) {
                            ("Dimensions", Some((round, _))) if !part => tb.check(t("Round"), round),
                            ("Materials and Finishes", Some((_, material))) => tb.pick(t("Material"), material, &materials),
                            _ => {}
                        }
                        if let Some(room) = &mut d.room {
                            room.rows(tb, g, &model);
                        }
                        if g == "Construction"
                            && let Some((_, thickness)) = &d.curtain
                        {
                            tb.row(t("Layout"), |ui, _| {
                                if wide_button(ui, t("Edit…")).clicked() {
                                    edit_pattern = true;
                                }
                            });
                            tb.shown(t("Thickness"), &model.length(*thickness));
                        }
                        if g == "Construction"
                            && let Some(height) = d.railing.as_ref().map(bimcraft_core::railings::height)
                        {
                            tb.row(t("Structure"), |ui, _| {
                                if wide_button(ui, t("Edit…")).clicked() {
                                    edit_railing = true;
                                }
                            });
                            tb.shown(t("Height"), &model.length(height));
                        }
                        if let Some(framing) = &mut d.framing {
                            framing.rows(tb, g, &materials, model.units);
                        }
                        if let Some(system) = &mut d.system {
                            system.rows(tb, g, &model, &materials);
                        }
                        // A wall's, floor's or roof's framing: every element of the type framed with the type picked, in the
                        // layer marked Framed (a wall's must be marked; a floor's and a roof's fall back to the thickest).
                        if g == "Construction"
                            && let Some((now, _)) = &mut d.wall_framing
                        {
                            let marked = d.layers.iter().any(|l| l.4 && l.0 == Function::Structure);
                            // As a wall's, the row is pickable only with a Structure layer marked Framed (or a framing
                            // already set, to change or clear it).
                            let can_pick = marked || !now.is_empty();
                            tb.row(t("Framing"), |ui, l| {
                                let none = t("None").to_string();
                                let missing = bimcraft_core::framing::PRESETS.into_iter().filter(|n| !model.types.framing.contains_key(*n));
                                let options: Vec<String> = std::iter::once(none.clone())
                                    .chain(model.types.framing.keys().cloned())
                                    .chain(missing.map(String::from))
                                    .collect();
                                let shown = if now.is_empty() { none.clone() } else { now.clone() };
                                let tall = ui.spacing().interact_size.y;
                                let wide = (ui.available_width() - tall - 4.0).max(40.0);
                                ui.add_enabled_ui(can_pick, |ui| {
                                    let picked = ui.allocate_ui(vec2(wide, tall), |ui| combo(ui, (0, "wall-type-framing"), l, &shown, &options)).inner;
                                    if let Some(n) = picked {
                                        *now = if n == none { String::new() } else { n };
                                    }
                                })
                                .response
                                .on_disabled_hover_text(t("Tick Framed on a Structure layer below to frame this type"));
                                let edit = t("Edit Framing Type");
                                let known = model.types.framing.contains_key(now.as_str());
                                let r = ui.add_enabled(known, Button::new("…").min_size(vec2(tall, tall)));
                                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, known, edit));
                                if r.on_hover_text(edit).clicked() {
                                    edit_framing_type = Some(now.clone());
                                }
                            });
                            // Unframed, a type with no Framed layer says nothing: the Framing row is simply disabled. Only a wall
                            // whose Framing is set but has no layer to stand its members in still says so, in red; a floor's
                            // and a roof's framing stands in the marked layer, else the thickest.
                            if d.category == "wall" && !marked && !now.is_empty() {
                                let say = t("Framed, but no layer is marked Framed: tick Framed on a Structure layer, or set Framing to None");
                                tb.full(|ui| {
                                    ui.add(egui::Label::new(RichText::new(say).color(pal().error).small()).wrap());
                                });
                            }
                        }
                        if let Some(rows) = &mut d.railing_rows {
                            rows.rows(tb, g, &model);
                        }
                        if g == "Construction" && layered {
                            let (out, inward) = if d.category == "wall" { (msg!("Out"), msg!("In")) } else { ("Up", "Down") };
                            let variable = matches!(d.category, "floor" | "roof");
                            let framed = matches!(d.category, "wall" | "floor" | "roof");
                            // A framed wall type's framed layer is as thick as its framing type's depth.
                            let lock = d
                                .wall_framing
                                .as_ref()
                                .and_then(|(now, _)| model.types.framing.get(now.as_str()).map(|f| f.depth).or_else(|| bimcraft_core::framing::preset(&model, now).map(|f| f.depth)))
                                .map(|depth| model.units.length(depth));
                            tb.full(|ui| layer_editor(ui, &mut d.layers, model.units, &materials, (out, inward), (variable, framed), lock.as_deref()));
                        }
                    }
                    if let Some(ramp) = &mut d.ramp {
                        ramp.show(tb, &model);
                    }
                    let f = Format::of(&model, d.show_units);
                    type_value_rows(tb, &mut d.project, &f);
                });
                });
                if let Some(f) = &mut d.framing {
                    f.seek = false;
                    let now = f.current(model.units);
                    ui.vertical(|ui| {
                        ui.set_width(FRAMING_PICTURE);
                        if crate::framing_diagram::show(ui, FRAMING_PICTURE, &now, &mut f.part) {
                            f.seek = true;
                        }
                    });
                }
                });
                typeprops::error(ui, d.error.as_deref());
            });
            crate::popup::footer(ui, |ui| {
                (ok, cancel, apply) = typeprops::foot(ui);
            });
        });
        if edit_pattern {
            let name = d.name.clone();
            self.open_curtain_editor(&name);
        }
        if edit_railing {
            let name = d.name.clone();
            self.open_railing_editor(&name);
        }
        let switch = match &asked {
            Some(Head::Switch(n)) => Some(n.clone()),
            _ => None,
        };
        let create = matches!(asked, Some(Head::Duplicate(_)));
        if let Some(Head::Rename(to)) = &asked {
            let p = json!({"category": d.category, "type": d.name, "name": to});
            if self.run_for_type("rename_type", p, &mut d.error) {
                if self.types.get(d.category) == Some(&d.name) {
                    self.types.insert(d.category, to.clone());
                }
                d.show(&Arc::clone(&self.session.model), to.clone());
            }
        }
        if let Some(n) = switch {
            d.show(&model, n);
        }
        if create && let Some(Head::Duplicate(new)) = asked.clone() {
            let layered = !model.type_layers(d.category, &d.name).is_empty();
            let made = match d.params(&new, model.units, layered) {
                Ok(mut p) => {
                    // A duplicate is round, and made of a material, as the type it copies is.
                    let types = serde_json::to_value(&model.types).unwrap_or_default();
                    let from = type_json(&types, d.category, &d.name);
                    // A structural duplicate carries its section, including a catalogue designation
                    // only while the dimensions still match. The command validates resized plates.
                    if let Some(profile) = from["profile"].as_object() {
                        let same_size = ["width", "depth"].iter().all(|key| p[*key] == from[*key]);
                        if same_size && let Some(name) = profile.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
                            p["profile"] = json!(name);
                        } else {
                            for key in ["shape", "web", "flange", "thickness", "radius", "turned"] {
                                if let Some(value) = profile.get(key) {
                                    p[key] = value.clone();
                                }
                            }
                        }
                    }
                    if d.shape.is_none() && d.framing.is_none() {
                        for key in ["round", "material"] {
                            if !from[key].is_null() {
                                p[key] = from[key].clone();
                            }
                        }
                    }
                    // A duplicate has the values the type it copies has.
                    let copy = json!({"category": d.category, "type": d.name, "copy_to": new});
                    let more = (!d.project.is_empty()).then_some(("type_parameter", copy));
                    self.run_type_commands(std::iter::once(("type", p)).chain(more).collect(), &mut d.error)
                }
                Err(e) => {
                    d.error = Some(e);
                    false
                }
            };
            if made {
                d.show(&self.session.model, new);
            }
        }
        if (apply || ok) && d.name.trim().is_empty() {
            d.error = Some(t("A type needs a name").into());
            ok = false;
        }
        if apply || ok {
            let values = type_value_changes(&d.project, model.units);
            let unchanged =
                TypeDialog::new(&model, d.category, d.name.clone(), Vec::new(), d.show_units).params(&d.name, model.units, false);
            let applied = match d.params(&d.name, model.units, false).and_then(|p| Ok((p, values?))) {
                Ok((p, values)) if values.is_empty() && unchanged.as_ref() == Ok(&p) => true,
                Ok((p, values)) => {
                    let set = json!({"category": d.category, "type": d.name, "values": values});
                    let more = (!values.is_empty()).then_some(("type_parameter", set));
                    self.run_type_commands(std::iter::once(("type", p)).chain(more).collect(), &mut d.error)
                }
                Err(e) => {
                    d.error = Some(e);
                    false
                }
            };
            ok &= applied;
            if applied {
                let name = d.name.clone();
                d.show(&Arc::clone(&self.session.model), name.clone());
                // A Framing System type or a Framing Rule saved reaches the systems already made from it: their rule is
                // copied again and their members laid, so a different rule changes what stands in them.
                match d.category {
                    "framingsystem" => self.sync_systems_of_type(&name),
                    "framing" => self.sync_systems_using_rule(&name),
                    _ => {}
                }
            }
        }
        // A framing type opened from a wall type's Framing: OK frames that wall type with the type shown (a copy made here too).
        if ok
            && d.category == "framing"
            && let Some(wt) = d.framing_for.clone()
            && self.session.model.types.wall.get(&wt).and_then(|t| t.framing.as_deref()) != Some(d.name.as_str())
        {
            self.run("type", json!({"category": "wall", "name": wt, "framing": d.name}));
        }
        if ok {
            let m = &self.session.model;
            // The walls a framing type was opened from are framed by it; other elements are of their type.
            let key = if d.category == "framing" { "framing" } else { "type" };
            if d.elements.is_empty() {
                self.types.insert(d.category, d.name.clone());
            } else if self.elements_json(m, &d.elements).iter().any(|j| j[key].as_str() != Some(d.name.as_str())) {
                self.modify_type(json!({"ids": d.elements, key: d.name}));
            }
        }
        // Edit Framing Type beside a wall type's Framing: the wall type as picked first, then the framing type's dialog for it.
        let edit_framing_type = edit_framing_type.filter(|_| match d.params(&d.name, model.units, false) {
            Ok(p) => self.run_type_commands(vec![("type", p)], &mut d.error),
            Err(e) => {
                d.error = Some(e);
                false
            }
        });
        // A Framing System type's Framing Rule: open it over this type, or make or delete one first.
        if let Some(system) = &mut d.system {
            let mut open = None;
            if system.new_framing {
                let mut name = "Framing Rule".to_string();
                let mut n = 2;
                while self.session.model.types.framing.contains_key(&name) {
                    name = format!("Framing Rule {n}");
                    n += 1;
                }
                self.run("type", json!({"category": "framing", "name": name}));
                system.framing_type = name.clone();
                system.new_framing = false;
                open = Some(name);
            } else if system.edit_framing && !system.framing_type.is_empty() {
                open = Some(system.framing_type.clone());
                system.edit_framing = false;
            }
            if system.delete_framing && !system.framing_type.is_empty() {
                let name = system.framing_type.clone();
                self.run("delete_type", json!({"category": "framing", "type": name}));
                system.framing_type.clear();
                system.delete_framing = false;
                self.type_dialog = Some(d);
                return;
            }
            if let Some(name) = open {
                let mut rule = TypeDialog::new(&self.session.model, "framing", name, Vec::new(), self.show_units);
                rule.back = Some(Box::new(d));
                self.type_dialog = Some(rule);
                return;
            }
        }
        if let Some(name) = edit_framing_type {
            let mut framing = TypeDialog::new(&self.session.model, "framing", name, Vec::new(), self.show_units);
            framing.framing_for = Some(d.name.clone());
            self.type_dialog = Some(framing);
        } else if ok || cancel || r.should_close() {
            // A Framing Rule opened from its Framing System type returns to that type when it closes.
            if let Some(back) = d.back.take() {
                let mut back = *back;
                let name = back.name.clone();
                back.show(&Arc::clone(&self.session.model), name);
                self.type_dialog = Some(back);
            }
        } else {
            self.type_dialog = Some(d);
        }
    }
}
