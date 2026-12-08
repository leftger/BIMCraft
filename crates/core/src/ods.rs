pub use bimcraft_office::ods::*;

const CATEGORIES: [&str; 4] = ["conduit", "cabletray", "wire", "cable"];
const HEADINGS: [&str; 7] = ["GUID", "Category", "Name", "Width_mm", "Depth_mm", "Round", "Material"];

pub(crate) fn catalogue_rows(model: &crate::model::Model) -> Result<Vec<Vec<String>>, String> {
    let mut rows = vec![HEADINGS.map(String::from).to_vec()];
    for category in CATEGORIES {
        let kind = crate::library::Kind::Type(category.into());
        for (name, ty) in model.types.runs.get(category).into_iter().flatten() {
            if rows.len() >= MAX_ROWS {
                return Err("ODS catalogue has too many rows".into());
            }
            let guid = model.library.guid(&kind, name).ok_or_else(|| format!("catalogue type `{name}` has no library GUID"))?;
            rows.push(vec![
                guid.to_string(),
                category.into(),
                name.clone(),
                ty.width.to_string(),
                ty.depth.to_string(),
                ty.round.to_string(),
                ty.material.clone(),
            ]);
        }
    }
    Ok(rows)
}

pub(crate) fn apply_catalogue(model: &mut crate::model::Model, rows: &[Vec<String>]) -> Result<usize, String> {
    if rows.first().is_none_or(|r| r.iter().map(String::as_str).ne(HEADINGS)) {
        return Err("ODS catalogue headings do not match the exported schema".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut count = 0;
    for (index, row) in rows.iter().enumerate().skip(1) {
        if row.iter().all(String::is_empty) {
            continue;
        }
        let line = index + 1;
        let [guid, category, name, width, depth, round, rest @ ..] = row.as_slice() else {
            return Err(format!("ODS row {line} needs GUID, category, name, width, depth and round columns"));
        };
        if rest.len() > 1 || !CATEGORIES.contains(&category.as_str()) || name.trim().is_empty() {
            return Err(format!("ODS row {line} needs a supported category, a type name and at most seven columns"));
        }
        if !seen.insert((category, name)) {
            return Err(format!("ODS catalogue repeats type `{name}` in `{category}`"));
        }
        let kind = crate::library::Kind::Type(category.clone());
        if guid.is_empty() {
            if model.library.id(&kind, name).is_some() {
                return Err(format!("ODS type `{name}` already exists; keep its GUID"));
            }
        } else {
            let guid: crate::ids::Guid =
                serde_json::from_value(serde_json::Value::String(guid.clone())).map_err(|e| format!("ODS row {line}: {e}"))?;
            let (_, entry) = model.library.by_guid(guid).ok_or_else(|| format!("ODS row {line} has a GUID outside this project"))?;
            if entry.kind != kind || entry.name != *name {
                return Err(format!("ODS row {line} GUID identifies a different category or type"));
            }
        }
        let dimension = |value: &str| -> Result<f64, String> {
            value
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.0 && *n <= crate::model::MAX_COORD)
                .ok_or_else(|| format!("ODS row {line} dimensions must be positive and within the coordinate limit"))
        };
        let (width, depth) = (dimension(width)?, dimension(depth)?);
        let round = round.parse().map_err(|_| format!("ODS row {line} Round must be true or false"))?;
        if round && width != depth {
            return Err(format!("ODS row {line} round type needs equal width and depth"));
        }
        let material = rest.first().cloned().unwrap_or_default();
        let ty = model.types.runs.entry(category.clone()).or_default().entry(name.clone()).or_default();
        ty.width = width;
        ty.depth = depth;
        ty.round = round;
        ty.material = material;
        count += 1;
    }
    Ok(count)
}
