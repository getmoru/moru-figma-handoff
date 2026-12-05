//! owner: optional Figma metadata acquisition and ordered diagnostics;
//! allowed imports: flow URL batching, JSON, and an injected read-only client;
//! forbidden imports: credentials, process execution, and filesystem writes;
//! callers/tests: native HTTP dispatch and offline metadata fixtures;
//! verification: paginated styles, variable access errors, and node reuse.
use super::{batches, normalize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use url::Url;

pub(crate) fn collect(
    input: &Value,
    mut get: impl FnMut(Url) -> Result<Value, String>,
) -> Result<Value, &'static str> {
    const INVALID: &str = "Invalid Figma metadata request.";
    let key = input["fileKey"]
        .as_str()
        .filter(|key| !key.is_empty())
        .ok_or(INVALID)?;
    let files = Url::parse("https://api.figma.com/v1/files/").map_err(|_| INVALID)?;
    let endpoint = |path: &[&str]| {
        let mut url = files.clone();
        if let Ok(mut parts) = url.path_segments_mut() {
            parts.pop_if_empty().push(key).extend(path.iter().copied());
        }
        url
    };
    let known = input["knownNodeIds"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .map(Value::as_str)
        .collect::<Option<HashSet<_>>>()
        .ok_or(INVALID)?;
    let include_fills = input["includeImageFills"].as_bool().ok_or(INVALID)?;
    let mut warnings = Vec::new();
    let fills = if include_fills {
        get(endpoint(&["images"])).unwrap_or_else(|error| {
            warnings.push(format!("Image fills fetch failed: {error}"));
            Value::Null
        })
    } else {
        Value::Null
    };
    let styles = named_styles(endpoint(&["styles"]), &mut get, &mut warnings);
    let variables = get(endpoint(&["variables", "local"])).unwrap_or_else(|error| {
        warnings.push(if error.contains("(403)") {
            "Variables fetch skipped: current access or plan cannot read /variables/local. The handoff remains usable without Dev Mode variables.".into()
        } else {
            format!("Variables fetch failed: {error}")
        });
        json!({})
    });
    let ids = styles["meta"]["styles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["node_id"].as_str())
        .filter(|id| !id.is_empty())
        .map(normalize);
    let (known_styles, missing): (Vec<_>, Vec<_>) = ids.partition(|id| known.contains(id.as_str()));
    let details = style_nodes(endpoint(&["nodes"]), &missing, &mut get, &mut warnings);
    Ok(json!({"metadata": {
        "fills": fills, "styles": styles, "variables": variables, "styleDetails": details,
        "knownStyleNodeIds": known_styles, "warnings": warnings,
    }}))
}

fn named_styles(
    endpoint: Url,
    get: &mut impl FnMut(Url) -> Result<Value, String>,
    warnings: &mut Vec<String>,
) -> Value {
    let mut first = None;
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut after: Option<String> = None;
    loop {
        let mut url = endpoint.clone();
        url.query_pairs_mut().append_pair("page_size", "1000");
        if let Some(cursor) = &after {
            url.query_pairs_mut().append_pair("after", cursor);
        }
        let page = match get(url) {
            Ok(page) => page,
            Err(error) if first.is_none() => {
                warnings.push(format!("Named styles fetch failed: {error}"));
                return json!({});
            }
            Err(error) => {
                warnings.push(format!(
                    "Named styles pagination stopped after {} styles: {error}",
                    rows.len()
                ));
                break;
            }
        };
        let meta = &page["meta"];
        rows.extend(
            meta["styles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row.is_object())
                .cloned(),
        );
        after = match &meta["cursor"]["after"] {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) if n.as_f64() != Some(0.0) => Some(n.to_string()),
            Value::Bool(true) => Some("True".into()),
            _ => None,
        };
        if first.is_none() {
            first = Some(page);
        }
        let Some(cursor) = &after else { break };
        if !seen.insert(cursor.clone()) {
            warnings.push(
                "Named styles pagination stopped because Figma returned a repeated cursor.".into(),
            );
            break;
        }
    }
    let mut output = first.unwrap_or_else(|| json!({}));
    let mut meta = output["meta"].as_object().cloned().unwrap_or_default();
    meta.insert("styles".into(), Value::Array(rows));
    meta.shift_remove("cursor");
    output["meta"] = Value::Object(meta);
    output
}

fn style_nodes(
    endpoint: Url,
    ids: &[String],
    get: &mut impl FnMut(Url) -> Result<Value, String>,
    warnings: &mut Vec<String>,
) -> Map<String, Value> {
    let mut result = Map::new();
    for url in batches(ids, &endpoint) {
        let response = match get(url) {
            Ok(response) => response,
            Err(error) => {
                warnings.push(format!("Style node detail fetch failed: {error}"));
                continue;
            }
        };
        let Some(nodes) = response.get("nodes") else {
            continue;
        };
        let Some(nodes) = nodes.as_object() else {
            warnings.push("Style node detail fetch returned a malformed nodes object.".into());
            continue;
        };
        for (id, node) in nodes {
            if node["document"].is_object() {
                result.insert(normalize(id), node["document"].clone());
            }
        }
    }
    result
}

#[cfg(test)]
#[path = "figma_metadata_tests.rs"]
mod tests;
