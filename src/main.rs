//! owner: standalone Figma command dispatch; allowed imports: std and local
//! command owners; forbidden imports: shell/effect orchestration; callers/tests:
//! public launcher and native CLI fixtures; verification: offline CLI tests.
mod bundle_directory;
mod cli_plan;
mod cli_smoke;
mod cli_validate;
mod figma_bundle_manifest;
mod figma_coverage;
mod figma_flow;
mod figma_flow_tree;
mod figma_frames;
mod figma_http;
mod figma_http_asset;
mod figma_http_origin;
mod figma_plan;
mod figma_render_batches;
mod figma_validation;
mod figma_validation_report;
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

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let tail: Vec<_> = args.collect();
    let (code, output, error) = match command.as_deref().and_then(|v| v.to_str()) {
        Some("--smoke-run") => return ExitCode::from(cli_smoke::run(&tail)),
        Some("extract") => cli_plan::run(&tail),
        Some("validate") => cli_validate::run(&tail),
        Some("--bundle-prepare") if tail.is_empty() => {
            local_projection(|text| figma_bundle_manifest::prepare(text, true))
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
            "Usage: moru-figma-handoff-native {extract --dry-run|validate} [arguments]\n".into(),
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
