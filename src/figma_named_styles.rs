//! owner: named color, text and effect tokens; allowed imports: pure style,
//! paint and effect projections; forbidden imports: provider and file I/O;
//! callers/tests: complete summary builder and named-style parity fixture;
//! verification: preserved style order, gradient rows and absent detail fields.
use super::{effect_projection, paint::Paint, target::Target, text_style};
use crate::python_json::{Object, PythonJson as Py, Value as Row};
use serde_json::{json, Value};

pub(super) fn build(styles: &Value, details: &Value, variables: &Value) -> Option<Value> {
    let styles = Py::parse(&styles.to_string())?;
    let details = Py::parse(&details.to_string())?;
    let mut colors = Vec::new();
    let mut texts = Vec::new();
    let mut effects = Vec::new();
    for style in styles["meta"]["styles"].as_array().into_iter().flatten() {
        let Some(kind @ ("FILL" | "TEXT" | "EFFECT")) = style["style_type"].as_str() else {
            continue;
        };
        let id = Target::normalize(style.get("node_id").map_or(Some(""), Row::as_str)?)?;
        let document = &details[&id];
        let mut row = Object::new();
        for key in ["key", "name", "description"] {
            row.insert(
                key.into(),
                style
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| Row::String(String::new())),
            );
        }
        row.insert("nodeId".into(), Row::String(id));
        match kind {
            "FILL" => {
                let (hex, gradients) = fills(&document["fills"])?;
                row.insert("hexValues".into(), Row::Array(hex));
                row.insert("gradientValues".into(), Row::Array(gradients));
                colors.push(Row::Object(row));
            }
            "TEXT" => {
                let empty = Object::new();
                let style =
                    text_style::project(document["style"].as_object().unwrap_or(&empty), None)?;
                for (key, value) in style.iter() {
                    row.insert(key.clone(), value.clone());
                }
                texts.push(Row::Object(row));
            }
            _ => {
                let projected = document["effects"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|effect| {
                        effect.is_object() && !matches!(effect["visible"], Row::Bool(false))
                    })
                    .map(|effect| effect_projection::project(effect).map(Row::Object))
                    .collect::<Option<Vec<_>>>()?;
                row.insert("effects".into(), Row::Array(projected));
                effects.push(Row::Object(row));
            }
        }
    }
    let encode =
        |rows| serde_json::from_str::<Value>(&Py::render(&Row::Array(rows), false, false)?).ok();
    Some(
        json!({"colorStyles": encode(colors)?, "textStyles": encode(texts)?,
                "effectStyles": encode(effects)?, "variables": variables}),
    )
}

fn fills(input: &Row) -> Option<(Vec<Row>, Vec<Row>)> {
    let mut hex = Vec::new();
    let mut gradients = Vec::new();
    for paint in input.as_array().into_iter().flatten() {
        if let Some(gradient) = Paint::gradient(paint)? {
            gradients.push(gradient);
        }
        if paint["type"].as_str() == Some("SOLID") && !matches!(paint["visible"], Row::Bool(false))
        {
            if let Some(value) = Paint::solid(&paint["color"], &paint["opacity"])? {
                hex.push(Row::String(value));
            }
        }
    }
    Some((hex, gradients))
}
