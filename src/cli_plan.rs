//! owner: offline extractor options and plan; allowed imports: local planning
//! helpers, environment and paths; forbidden imports: filesystem writes and
//! network; callers/tests: CLI dispatch; verification: Python CLI plan parity.
use crate::{figma_extract_options::Plan, figma_plan, text::Text};
use serde_json::{json, Value};
use std::{env, ffi::OsString, path::PathBuf};

const HELP: &str = "Usage: moru-figma-handoff extract [--dry-run] [--url URL | --file-key KEY --node-id ID]\n\
Options: --name NAME --out DIR --token-env VAR --format png|jpg|svg|pdf --scale N\n\
         --max-flow-depth N --timeout N --no-images --include-image-fills --export-assets --max-assets N\n";

pub(crate) fn run(args: &[OsString]) -> (u8, String, String) {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return (0, HELP.into(), String::new());
    }
    match plan(args) {
        Ok(plan) if plan.dry => (0, plan.output, String::new()),
        Ok(plan) => crate::cli_extract::run(&plan),
        Err(error) => (2, String::new(), format!("ERROR: {error}\n")),
    }
}

fn plan(args: &[OsString]) -> Result<Plan, String> {
    let mut fields = json!({
        "url": null, "file_key": null, "node_id": null, "name": null,
        "images": true, "format": "png", "scale": 2.0, "max_flow_depth": 4,
        "timeout": 60, "export_assets": false, "max_assets": null,
    });
    let mut output = None;
    let mut dry = false;
    let mut token_env = "FIGMA_TOKEN".to_owned();
    let mut include_image_fills = false;
    let mut argv = args.iter();
    while let Some(arg) = argv.next() {
        let arg = arg.to_str().ok_or("arguments must be valid UTF-8")?;
        match arg {
            "--dry-run" => dry = true,
            "--no-images" => fields["images"] = json!(false),
            "--export-assets" => fields["export_assets"] = json!(true),
            "--include-image-fills" => include_image_fills = true,
            _ => {
                let (option, value) = if let Some(pair) = arg.split_once('=') {
                    pair
                } else {
                    let value = argv
                        .next()
                        .and_then(|value| value.to_str())
                        .ok_or_else(|| format!("missing value for {arg}"))?;
                    (arg, value)
                };
                if option == "--token-env" {
                    token_env = value.to_owned();
                } else {
                    set_option(&mut fields, &mut output, option, value)?;
                }
            }
        }
    }
    if !fields["scale"]
        .as_f64()
        .is_some_and(|scale| (0.01..=4.0).contains(&scale))
    {
        return Err("--scale must be between 0.01 and 4.0.".into());
    }
    if fields["timeout"].as_i64().is_some_and(|value| value <= 0) {
        return Err("--timeout must be greater than zero.".into());
    }
    for (key, option) in [
        ("max_flow_depth", "--max-flow-depth"),
        ("max_assets", "--max-assets"),
    ] {
        if fields[key].as_i64().is_some_and(|value| value < 0) {
            return Err(format!("{option} must not be negative."));
        }
    }
    fields["output_base"] = json!(output_base(output)?);
    let result = figma_plan::render(&fields.to_string()).ok_or("invalid Figma URL or node id")?;
    if let Some(error) = result["error"].as_str() {
        return Err(error.into());
    }
    let output = result["stdout"]
        .as_str()
        .ok_or("could not render extraction plan")?
        .to_owned();
    Ok(Plan {
        output,
        dry,
        token_env,
        include_image_fills,
        source_url: fields["url"].take(),
    })
}

fn set_option(
    fields: &mut Value,
    output: &mut Option<String>,
    option: &str,
    value: &str,
) -> Result<(), String> {
    match option {
        "--out" => *output = Some(value.into()),
        "--url" | "--file-key" | "--node-id" | "--name" => {
            fields[option[2..].replace('-', "_")] = json!(value);
        }
        "--format" if matches!(value, "png" | "jpg" | "svg" | "pdf") => {
            fields["format"] = json!(value)
        }
        "--scale" => {
            let scale: f64 = value.parse().map_err(|_| "--scale must be a number.")?;
            fields["scale"] = json!(scale);
        }
        "--timeout" | "--max-flow-depth" | "--max-assets" => {
            let number: i64 = value
                .parse()
                .map_err(|_| format!("{option} must be an integer."))?;
            fields[option[2..].replace('-', "_")] = json!(number);
        }
        _ => return Err(format!("unknown option: {option}")),
    }
    Ok(())
}

fn output_base(value: Option<String>) -> Result<String, String> {
    let path = match value.as_deref() {
        Some("~") => home()?,
        Some(value) if value.starts_with("~/") => home()?.join(&value[2..]),
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => env::current_dir()
            .map_err(|err| err.to_string())?
            .join(".figma-handoff-work"),
    };
    path.to_str()
        .map(Text::norm_path)
        .ok_or("output directory must be valid UTF-8".into())
}

fn home() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set".into())
}
