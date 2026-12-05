//! owner: construct the complete schema-4 extraction summary; allowed imports:
//! Figma analysis owners, ordered JSON and collections; forbidden imports:
//! I/O, network and credentials; callers/tests: extractor and summary fixtures;
//! verification: native versus reference fixture equality.
use crate::{
    figma_component_catalog, figma_layout_metrics, figma_layout_nodes, figma_variables,
    figma_visibility_inventory, number, paint, python_json::PythonJson, target,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[path = "figma_asset_candidates.rs"]
mod asset_candidates;
#[path = "figma_asset_inventory.rs"]
mod asset_inventory;
#[path = "figma_color_candidates.rs"]
mod color_candidates;
#[path = "figma_component_blueprints.rs"]
mod component_blueprints;
#[path = "figma_effect_candidates.rs"]
mod effect_candidates;
#[path = "figma_effect_projection.rs"]
mod effect_projection;
#[path = "figma_gradient_candidates.rs"]
mod gradient_candidates;
#[path = "figma_named_styles.rs"]
mod named_styles;
#[path = "figma_prototype_interactions.rs"]
mod prototype_interactions;
#[path = "figma_referenced_styles.rs"]
mod referenced_styles;
#[path = "figma_text_runs.rs"]
mod text_runs;
#[path = "figma_text_style.rs"]
mod text_style;
#[path = "figma_text_styles.rs"]
mod text_styles;

pub(super) fn build(input: &Value) -> Option<Value> {
    let documents = input.get("documents")?.as_object()?;
    let roots: Vec<_> = documents.values().collect();
    let layout = decode(
        figma_layout_nodes::summarize(&json!(roots).to_string())?,
        "layout_nodes_json",
    )?;
    let inventory = decode(
        figma_visibility_inventory::build(&layout.to_string())?,
        "inventory_json",
    )?;
    let visible = inventory["renderedNodeIds"].as_array()?;
    let rendered: HashSet<_> = visible.iter().map(Value::as_str).collect::<Option<_>>()?;
    let (nodes, names) = collect_nodes(documents, &rendered)?;
    let implementation = json!(nodes).to_string();
    let variables = decode(
        figma_variables::parse(&input["variables"].to_string())?,
        "variables_json",
    )?;
    let components = decode(
        figma_component_catalog::summarize(
            &json!({
                "documents": documents, "index": input["component_index"], "included": visible,
            })
            .to_string(),
        )?,
        "rows_json",
    )?;
    let labels = component_labels(&components)?;
    let candidates = decode(
        asset_candidates::summarize(
            &json!({
                "nodes": nodes, "documents": documents, "component_labels": labels,
            })
            .to_string(),
        )?,
        "assets_json",
    )?;
    let blueprints = decode(
        component_blueprints::summarize(
            &json!({
                "documents": documents, "components": components, "included": visible,
                "asset_dedup_by_id": asset_keys(candidates.as_array()?), "max_nodes": 80,
            })
            .to_string(),
        )?,
        "rows_json",
    )?;
    let mut edges = input["flow_edges"]
        .as_array()?
        .iter()
        .filter(|edge| {
            edge["fromNodeId"]
                .as_str()
                .and_then(target::Target::normalize)
                .is_some_and(|id| rendered.contains(id.as_str()))
        })
        .cloned()
        .collect::<Vec<_>>();
    name_destinations(&mut edges, &names);
    let interactions = decode(
        prototype_interactions::summarize(&implementation)?,
        "interactions",
    )?;
    let mut interactions = interactions.as_array()?.clone();
    name_destinations(&mut interactions, &names);
    let tokens = named_styles::build(
        &input["named_styles"],
        &input["style_node_details"],
        &variables,
    )?;
    let parsed_nodes = PythonJson::parse(&implementation)?;
    let parsed_variables = PythonJson::parse(&variables.to_string())?;
    let parsed_nodes = parsed_nodes.as_array()?;
    let (colors, gradients, effects) = decode_paints(parsed_nodes, &parsed_variables)?;

    Some(json!({
        "schemaVersion": 4,
        "meta": {
            "generatedAt": input.get("generated_at")?.as_str()?, "fileKey": input.get("file_key")?.as_str()?,
            "startNodeId": input.get("start_node_id")?.as_str()?, "sourceUrl": input["source_url"],
        },
        "screens": screens(documents, &input["image_paths"])?,
        "flowEdges": edges, "flowInteractions": interactions, "designTokens": tokens,
        "referencedStyles": decode(referenced_styles::build(&json!({
            "file_styles": input["file_styles"], "documents": documents,
        }).to_string())?, "catalogs_json")?,
        "components": components, "componentBlueprints": blueprints,
        "colors": colors, "gradients": gradients,
        "textStyles": decode(text_styles::summarize(&implementation)?, "rows_json")?,
        "textRuns": decode(text_runs::summarize(&implementation)?, "rows_json")?,
        "effects": effects, "layoutMetrics": figma_layout_metrics::summarize(&implementation)?["metrics"],
        "layoutNodes": layout, "implementationInventory": inventory,
        "assetCandidates": candidates,
        "assetInventory": decode(asset_inventory::build(&candidates.to_string())?, "assets_json")?,
        "warnings": input["warnings"],
    }))
}

fn decode(receipt: Value, key: &str) -> Option<Value> {
    serde_json::from_str(receipt.get(key)?.as_str()?).ok()
}

fn decode_paints(
    nodes: &[crate::python_json::Value],
    variables: &crate::python_json::Value,
) -> Option<(Value, Value, Value)> {
    let encode = |values| {
        serde_json::from_str(&PythonJson::render(
            &crate::python_json::Value::Array(values),
            false,
            false,
        )?)
        .ok()
    };
    Some((
        encode(color_candidates::summarize(nodes, variables)?)?,
        encode(gradient_candidates::summarize(nodes)?)?,
        encode(effect_candidates::summarize(nodes)?)?,
    ))
}

fn collect_nodes(
    documents: &Map<String, Value>,
    rendered: &HashSet<&str>,
) -> Option<(Vec<Value>, HashMap<String, String>)> {
    let mut pending: Vec<_> = documents.values().rev().collect();
    let mut names = HashMap::new();
    let mut visible = Vec::new();
    while let Some(node) = pending.pop() {
        if let Some(children) = node["children"].as_array() {
            pending.extend(children.iter().rev());
        }
        if let Some(id) = node["id"].as_str().filter(|id| !id.is_empty()) {
            let id = target::Target::normalize(id)?;
            if !names.contains_key(&id) {
                if rendered.contains(id.as_str()) {
                    let fields = node
                        .as_object()?
                        .iter()
                        .filter(|(key, _)| *key != "children")
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
                    visible.push(Value::Object(fields));
                }
                names.insert(id, node["name"].as_str().unwrap_or("").to_owned());
            }
        }
    }
    Some((visible, names))
}

fn screens(documents: &Map<String, Value>, images: &Value) -> Option<Vec<Value>> {
    let empty = json!("");
    documents.iter().map(|(id, node)| {
        let measure = |key| {
            let raw = PythonJson::parse(&node["absoluteBoundingBox"][key].to_string())?;
            let rounded = paint::Paint::rounded(&raw)?;
            serde_json::from_str::<Value>(&PythonJson::render(&rounded, false, false)?).ok()
        };
        Some(json!({
            "id": id, "name": node.get("name").unwrap_or(&empty), "type": node.get("type").unwrap_or(&empty),
            "width": measure("width")?, "height": measure("height")?, "imagePath": images[id],
        }))
    }).collect()
}

fn name_destinations(rows: &mut [Value], names: &HashMap<String, String>) {
    for row in rows {
        let label = row["toNodeId"]
            .as_str()
            .and_then(|id| names.get(id))
            .map(String::as_str)
            .unwrap_or("");
        row["toName"] = json!(label);
    }
}

fn component_labels(components: &Value) -> Option<Map<String, Value>> {
    components
        .as_array()?
        .iter()
        .map(|row| {
            let label = row["componentSetName"]
                .as_str()
                .filter(|value| !value.is_empty())
                .or_else(|| row["name"].as_str())
                .unwrap_or("");
            Some((row["componentId"].as_str()?.to_owned(), json!(label)))
        })
        .collect()
}

fn asset_keys(candidates: &[Value]) -> Map<String, Value> {
    candidates
        .iter()
        .filter_map(|row| {
            let id = row["id"].as_str().filter(|id| !id.is_empty())?;
            let key = row["dedupKey"].as_str().filter(|key| !key.is_empty())?;
            Some((id.to_owned(), json!(key)))
        })
        .collect()
}
