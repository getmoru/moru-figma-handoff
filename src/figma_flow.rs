//! owner: breadth-first Figma node fetch and merging; allowed imports: URL
//! construction, bounded JSON and edge traversal; forbidden imports: credentials
//! and filesystem writes; callers/tests: native HTTP helper and mock flow tests.
use crate::{figma_flow_tree, target::Target};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use url::Url;

#[path = "figma_metadata.rs"]
pub(super) mod metadata;

#[derive(Default)]
pub(crate) struct FigmaFlow {
    seen: HashSet<String>,
    documents: Map<String, Value>,
    styles: Map<String, Value>,
    components: Map<String, Value>,
    component_sets: Map<String, Value>,
    edges: Vec<Value>,
    edge_keys: HashSet<(String, String)>,
    raw: Vec<Value>,
    warnings: Vec<String>,
}

impl FigmaFlow {
    pub(crate) fn fetch(
        key: &str,
        start: &str,
        depth_limit: u64,
        mut get: impl FnMut(Url) -> Result<Value, String>,
    ) -> Result<Value, &'static str> {
        let mut result = Self::default();
        let mut pending = vec![start.to_owned()];
        let mut endpoint =
            Url::parse("https://api.figma.com/v1/files/").map_err(|_| "Invalid Figma API URL.")?;
        endpoint
            .path_segments_mut()
            .map_err(|_| "Invalid Figma API URL.")?
            .pop_if_empty()
            .push(key)
            .push("nodes");
        for depth in 0..=depth_limit {
            pending.retain(|id| !result.seen.contains(id));
            if pending.is_empty() {
                break;
            }
            let mut next = Vec::new();
            for (index, url) in batches(&pending, &endpoint).into_iter().enumerate() {
                let batch = index + 1;
                match get(url) {
                    Err(error) => result.warnings.push(format!(
                        "Figma nodes fetch failed at depth {depth} batch {batch}: {error}"
                    )),
                    Ok(response) => {
                        if response_error(&response) {
                            let status = response.get("status").map_or("None".into(), value_text);
                            result.warnings.push(format!("Figma nodes API returned an error response at depth {depth} batch {batch}: status={status}"));
                        } else {
                            result.merge(&response, depth < depth_limit, &mut next)?;
                        }
                        result.raw.push(response);
                    }
                }
            }
            pending = next;
        }
        Ok(
            json!({"raw":result.raw, "documents":result.documents, "edges":result.edges, "styles":result.styles,
            "componentIndex":{"components":result.components,"componentSets":result.component_sets},"warnings":result.warnings}),
        )
    }

    fn merge(
        &mut self,
        response: &Value,
        expand: bool,
        next: &mut Vec<String>,
    ) -> Result<(), &'static str> {
        let Some(nodes) = response.get("nodes").and_then(Value::as_object) else {
            if response.get("nodes").is_some() {
                self.warnings
                    .push("Figma nodes API returned a malformed nodes object.".into());
            }
            return Ok(());
        };
        for (requested, payload) in nodes {
            let requested = normalize(requested);
            self.seen.insert(requested.clone());
            if !payload.is_object() {
                self.warnings
                    .push(format!("Node {requested} was not returned by Figma."));
                continue;
            }
            let Some(doc) = payload.get("document").filter(|v| v.is_object()) else {
                self.warnings
                    .push(format!("Node {requested} has no document payload."));
                continue;
            };
            let id = doc
                .get("id")
                .map(|v| normalize(&value_text(v)))
                .unwrap_or(requested);
            self.seen.insert(id.clone());
            self.documents.insert(id, doc.clone());
            merge_mapping(&mut self.styles, &payload["styles"], true);
            merge_mapping(&mut self.components, &payload["components"], false);
            merge_mapping(&mut self.component_sets, &payload["componentSets"], false);
            let edges = figma_flow_tree::collect_rows(doc);
            for edge in edges {
                let from = edge["fromNodeId"]
                    .as_str()
                    .ok_or("Invalid prototype source.")?
                    .to_owned();
                let to = edge["toNodeId"]
                    .as_str()
                    .ok_or("Invalid prototype destination.")?
                    .to_owned();
                if expand && !self.seen.contains(&to) && !next.contains(&to) {
                    next.push(to.clone());
                }
                if self.edge_keys.insert((from, to)) {
                    self.edges.push(edge);
                }
            }
        }
        Ok(())
    }
}

fn batches(ids: &[String], endpoint: &Url) -> Vec<Url> {
    let url = |ids: &[&str]| {
        let mut url = endpoint.clone();
        url.query_pairs_mut().append_pair("ids", &ids.join(","));
        url
    };
    let mut result = Vec::new();
    let mut pending = Vec::new();
    for id in ids {
        pending.push(id.as_str());
        if pending.len() > 1
            && (pending.len() > 100 || url(&pending).query().unwrap_or("").len() > 7000)
        {
            let last = pending.pop().unwrap_or_default();
            result.push(url(&pending));
            pending = vec![last];
        }
    }
    if !pending.is_empty() {
        result.push(url(&pending));
    }
    result
}

fn normalize(id: &str) -> String {
    Target::normalize(id).unwrap_or_else(|| id.trim().to_owned())
}

fn value_text(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

fn merge_mapping(target: &mut Map<String, Value>, source: &Value, normalized: bool) {
    if let Some(source) = source.as_object() {
        target.extend(source.iter().map(|(key, value)| {
            (
                if normalized {
                    normalize(key)
                } else {
                    key.clone()
                },
                value.clone(),
            )
        }));
    }
}

fn response_error(response: &Value) -> bool {
    let error = match &response["error"] {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64() != Some(0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    };
    error
        || response
            .get("status")
            .is_some_and(|value| value_text(value).starts_with(['4', '5']))
}

#[cfg(test)]
#[path = "figma_flow_tests.rs"]
mod tests;
