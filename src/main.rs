//! owner: standalone Figma command dispatch; allowed imports: std and local
//! command owners; forbidden imports: shell/effect orchestration; callers/tests:
//! public launcher and native CLI fixtures; verification: offline CLI tests.
mod bundle_directory;
mod cli_extract;
mod cli_plan;
mod cli_smoke;
mod cli_validate;
mod figma_bundle_file;
mod figma_bundle_manifest;
mod figma_bundle_output;
mod figma_component_catalog;
mod figma_coverage;
mod figma_extract_options;
mod figma_flow;
mod figma_flow_tree;
mod figma_frames;
mod figma_http;
mod figma_http_asset;
mod figma_http_origin;
mod figma_layout_metrics;
mod figma_layout_nodes;
mod figma_plan;
mod figma_render;
mod figma_render_batches;
mod figma_summary;
mod figma_transport;
mod figma_validation;
mod figma_validation_report;
mod figma_variables;
mod figma_visibility_inventory;
#[path = "figma_number.rs"]
mod number;
#[path = "figma_paint.rs"]
mod paint;
mod python_input_file;
mod python_json;
mod python_sum;
mod python_text;
mod smoke_inspect;
#[cfg(test)]
mod smoke_workspace;
#[path = "figma_target.rs"]
mod target;
mod text;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

// Preserve the Python 3.9 reference's integer grammar.
const INTEGER_DIGIT_LIMIT: usize = 0;

// Internal projections may aggregate several bounded Figma API responses.
const MAX_HANDOFF_BYTES: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let tail: Vec<_> = args.collect();
    let (code, output, error) = match command.as_deref().and_then(|v| v.to_str()) {
        Some("smoke") => cli_smoke::run(&tail),
        Some("extract") => cli_plan::run(&tail),
        Some("validate") => cli_validate::run(&tail),
        Some("--bundle-prepare") if tail.is_empty() => {
            local_projection(|text| figma_bundle_manifest::prepare(text, true))
        }
        Some("--bundle-write") if tail.is_empty() => {
            local_projection(|text| Some(figma_bundle_output::write_bundle(text)))
        }
        Some("--figma-variables") if tail.is_empty() => local_projection(figma_variables::parse),
        Some("--figma-component-catalog") if tail.is_empty() => {
            local_projection(figma_component_catalog::summarize)
        }
        Some("--figma-summary") if tail.is_empty() => {
            local_projection(|text| figma_summary::build(&serde_json::from_str(text).ok()?))
        }
        Some("--figma-layout-metrics") if tail.is_empty() => {
            local_projection(figma_layout_metrics::summarize)
        }
        Some("--figma-layout-nodes") if tail.is_empty() => {
            local_projection(figma_layout_nodes::summarize)
        }
        Some("--figma-visibility-inventory") if tail.is_empty() => {
            local_projection(figma_visibility_inventory::build)
        }
        Some("--smoke-inspect") if tail.is_empty() => {
            local_projection(|text| smoke_inspect::inspect(&serde_json::from_str(text).ok()?))
        }
        Some("--figma-request") if tail.is_empty() => local_projection(|text| {
            let input = serde_json::from_str(text).ok()?;
            Some(
                figma_http::FigmaHttp::run(&input)
                    .unwrap_or_else(|error| serde_json::json!({"error": error})),
            )
        }),
        Some("--version") => (0, include_str!("../VERSION").to_owned(), String::new()),
        None | Some("-h" | "--help") => (
            0,
            "Usage: moru-figma-handoff-native {extract|validate|smoke} [arguments]\n".into(),
            String::new(),
        ),
        _ => (
            2,
            String::new(),
            "Unknown native command. Run --help.\n".into(),
        ),
    };
    if io::stdout().lock().write_all(output.as_bytes()).is_err()
        || io::stderr().lock().write_all(error.as_bytes()).is_err()
    {
        return ExitCode::FAILURE;
    }
    ExitCode::from(code)
}

fn local_projection(
    project: impl FnOnce(&str) -> Option<serde_json::Value>,
) -> (u8, String, String) {
    use std::io::Read as _;

    const LIMIT: u64 = 1024 * 1024;
    let mut text = String::new();
    if io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .is_ok()
        && text.len() as u64 <= LIMIT
    {
        if let Some(receipt) = project(&text) {
            return (0, receipt.to_string(), String::new());
        }
    }
    (2, String::new(), String::new())
}
