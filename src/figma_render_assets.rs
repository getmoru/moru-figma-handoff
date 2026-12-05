//! owner: group render assets by candidate key and resolve per-format fallbacks;
//! allowed imports: pure candidate metadata and the renderer batch owner;
//! forbidden imports: direct network, filesystem and credentials; callers/tests:
//! the native extractor and offline renderer fixtures; verification: cap,
//! deduplication, and first successful fallback.
use super::{normalized, ImageBatch, Renderer};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

struct Group {
    members: Vec<String>,
    name: String,
    format: &'static str,
    ancestors: Vec<(String, String)>,
}

fn groups(candidates: &[Value]) -> Vec<Group> {
    let mut seen = HashSet::new();
    let mut positions = HashMap::new();
    let mut result: Vec<Group> = Vec::new();
    for candidate in candidates {
        let Some(id) = candidate["id"].as_str().and_then(normalized) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let key = candidate["dedupKey"]
            .as_str()
            .filter(|key| !key.is_empty())
            .unwrap_or(&id)
            .to_owned();
        let index = *positions.entry(key).or_insert(result.len());
        if let Some(group) = result.get_mut(index) {
            group.members.push(id);
            continue;
        }
        let name = candidate["name"].as_str().unwrap_or(&id).to_owned();
        let format = if candidate["imageRefs"]
            .as_array()
            .is_some_and(|refs| !refs.is_empty())
        {
            "png"
        } else {
            "svg"
        };
        let ancestors = candidate["renderFallbackIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|ancestor| {
                let id = normalized(ancestor["id"].as_str()?)?;
                let name = ancestor["name"].as_str().unwrap_or(&id).to_owned();
                Some((id, name))
            })
            .collect();
        result.push(Group {
            members: vec![id],
            name,
            format,
            ancestors,
        });
    }
    result
}

pub(super) fn render(
    renderer: &Renderer<'_>,
    candidates: &[Value],
    scale: f64,
    cap: Option<usize>,
    warnings: &mut Vec<String>,
) -> Result<Map<String, Value>, String> {
    let mut groups = groups(candidates);
    if let Some(cap) = cap.filter(|cap| groups.len() > *cap) {
        warnings.push(format!(
            "Asset cap reached: rendered {cap} of {} unique assets (--max-assets={cap}); {} skipped.",
            groups.len(), groups.len() - cap
        ));
        groups.truncate(cap);
    }
    let mut result = Map::new();
    let mut fallbacks = HashMap::new();
    for (format, scale, raw) in [
        ("svg", 1.0, c"asset-image-response-svg.json"),
        ("png", scale, c"asset-image-response-png.json"),
    ] {
        let selected: Vec<_> = groups
            .iter()
            .filter(|group| group.format == format)
            .collect();
        let ids: Vec<_> = selected
            .iter()
            .map(|group| group.members[0].clone())
            .collect();
        let names = selected
            .iter()
            .map(|group| (group.members[0].clone(), json!(group.name)))
            .collect();
        let mut discard = Vec::new();
        result.extend(renderer.images(
            ImageBatch {
                ids: &ids,
                names: &names,
                directory: "assets",
                format,
                scale,
                raw,
            },
            &mut discard,
        )?);
    }
    for (format, scale, raw) in [
        ("svg", 1.0, c"asset-fallback-response-svg.json"),
        ("png", scale, c"asset-fallback-response-png.json"),
    ] {
        let mut names = Map::new();
        for group in groups
            .iter()
            .filter(|group| group.format == format && !result.contains_key(&group.members[0]))
        {
            for (id, name) in &group.ancestors {
                names.entry(id.clone()).or_insert_with(|| json!(name));
            }
        }
        let ids: Vec<_> = names.keys().cloned().collect();
        let mut discard = Vec::new();
        for (id, path) in renderer.images(
            ImageBatch {
                ids: &ids,
                names: &names,
                directory: "assets",
                format,
                scale,
                raw,
            },
            &mut discard,
        )? {
            fallbacks.insert((format, id), path);
        }
    }
    for group in groups {
        let original = &group.members[0];
        let winner = result
            .get(original)
            .or_else(|| {
                group
                    .ancestors
                    .iter()
                    .find_map(|(id, _)| fallbacks.get(&(group.format, id.clone())))
            })
            .cloned();
        if let Some(path) = winner {
            result.extend(group.members.into_iter().map(|id| (id, path.clone())));
        } else {
            warnings.push(format!(
                "Asset not renderable standalone (leaf vector/glyph, Figma limitation): {} ({original})",
                group.name
            ));
        }
    }
    Ok(result)
}
