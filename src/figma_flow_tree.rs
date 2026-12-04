//! owner: offline Figma prototype flow-tree edge extraction; allowed imports:
//! ordered JSON, node ID normalization and std collections; forbidden imports:
//! I/O, network and Figma provider access; callers/tests: FigmaProcess and
//! flow-tree parity fixtures; verification: nested transition discovery, order,
//! ID normalization, self-loop filtering and Unicode IDs.
use super::target::Target;
use crate::{python_json::PythonJson, python_text::PythonText};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

enum WalkItem<'a> {
    Entry(&'a str, &'a Value),
    Value(&'a Value),
}

fn is_transition_key(key: &str) -> bool {
    let lower = key.to_lowercase();
    lower == "transitionnodeid" || (lower.contains("destination") && lower.contains("id"))
}

fn looks_like_node_id(value: &str) -> bool {
    !value.is_empty()
        && value.split(';').all(|segment| {
            let body = segment.strip_prefix('I').unwrap_or(segment);
            let Some((left, right)) = body.split_once(':').or_else(|| body.split_once('-')) else {
                return false;
            };
            !left.is_empty()
                && !right.is_empty()
                && left.chars().all(PythonText::decimal)
                && right.chars().all(PythonText::decimal)
        })
}

fn find_transition_ids(node: &Map<String, Value>) -> Vec<String> {
    let mut stack: Vec<WalkItem<'_>> = node
        .iter()
        .filter(|(key, _)| key.as_str() != "children")
        .map(|(key, value)| WalkItem::Entry(key.as_str(), value))
        .collect();
    stack.reverse();
    let mut seen = HashSet::new();
    let mut targets = Vec::new();

    while let Some(item) = stack.pop() {
        match item {
            WalkItem::Entry(key, child) => {
                if is_transition_key(key) {
                    if let Some(text) = child.as_str() {
                        if looks_like_node_id(text) {
                            let target_id = normalize(text);
                            if seen.insert(target_id.clone()) {
                                targets.push(target_id);
                            }
                            continue;
                        }
                    }
                }
                stack.push(WalkItem::Value(child));
            }
            WalkItem::Value(Value::Object(map)) => {
                let start = stack.len();
                stack.extend(
                    map.iter()
                        .map(|(key, value)| WalkItem::Entry(key.as_str(), value)),
                );
                stack[start..].reverse();
            }
            WalkItem::Value(Value::Array(items)) => {
                stack.extend(items.iter().rev().map(WalkItem::Value));
            }
            WalkItem::Value(_) => {}
        }
    }

    targets
}

pub(super) fn collect_rows(root: &Value) -> Vec<Value> {
    let mut stack = vec![root];
    let mut rows = Vec::new();

    while let Some(node) = stack.pop() {
        let Some(obj) = node.as_object() else {
            continue;
        };
        if let Some(children) = node["children"].as_array() {
            stack.extend(children.iter().rev());
        }
        let raw_id = obj.get("id").map(value_text).unwrap_or_default();
        let node_id = normalize(&raw_id);
        if node_id.is_empty() {
            continue;
        }
        let from_name = obj.get("name").map(value_text).unwrap_or_default();
        for target_id in find_transition_ids(obj) {
            if target_id == node_id {
                continue;
            }
            rows.push(json!({"fromNodeId":node_id, "fromName":from_name, "toNodeId":target_id}));
        }
    }

    rows
}

fn normalize(value: &str) -> String {
    Target::normalize(value).unwrap_or_else(|| value.trim().to_owned())
}

fn value_text(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    PythonJson::parse(&value.to_string())
        .map_or_else(|| value.to_string(), |v| PythonJson::string(&v))
}

#[cfg(test)]
#[path = "figma_flow_tree_tests.rs"]
mod tests;
