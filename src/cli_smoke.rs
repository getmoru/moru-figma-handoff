//! owner: live smoke orchestration; allowed imports: CLI planning, temporary
//! files and the offline inspector; forbidden imports: HTTP and persistent
//! storage; callers/tests: CLI dispatch; verification: extraction and cleanup.
use crate::{cli_plan, smoke_inspect, text::Text};
use serde_json::json;
use std::{env, ffi::OsString, io, path::PathBuf};

const HELP: &str =
    "Usage: moru-figma-handoff smoke [--url URL] [--scale N] [--token-env VAR] [--quick]\n";
type Outcome = (u8, String, String);

struct Options<'a> {
    url: Option<&'a str>,
    token_env: &'a str,
    quick: bool,
    scale: f64,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [OsString]) -> Option<Self> {
        let mut options = Self {
            url: None,
            token_env: "FIGMA_TOKEN",
            quick: false,
            scale: 3.0,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let arg = arg.to_str()?;
            if arg == "--quick" {
                options.quick = true;
                continue;
            }
            let (key, value) = match arg.split_once('=') {
                Some(pair) => pair,
                None => (arg, args.next()?.to_str()?),
            };
            match key {
                "--url" => options.url = Some(value),
                "--scale" => options.scale = Text::py_strip(value).parse().ok()?,
                "--token-env" if !value.is_empty() && !value.contains(['=', '\0']) => {
                    options.token_env = value;
                }
                _ => return None,
            }
        }
        Some(options)
    }
}

fn tail(text: &str, limit: usize) -> &str {
    let trimmed = Text::py_strip(text);
    let start = trimmed
        .char_indices()
        .rev()
        .nth(limit - 1)
        .map_or(0, |(i, _)| i);
    &trimmed[start..]
}

fn extract(
    workspace: tempfile::TempDir,
    options: &Options<'_>,
    url: &str,
    run_extract: impl FnOnce(&[OsString]) -> Outcome,
) -> io::Result<Outcome> {
    let mut args: Vec<_> = ["--url", url, "--name", "smoke", "--out"]
        .into_iter()
        .map(OsString::from)
        .collect();
    args.push(workspace.path().as_os_str().to_owned());
    args.extend(
        [
            "--scale",
            &options.scale.to_string(),
            "--token-env",
            options.token_env,
        ]
        .into_iter()
        .map(OsString::from),
    );
    if !options.quick {
        args.push("--export-assets".into());
    }
    let (code, stdout, stderr) = run_extract(&args);
    let mut output = format!("{}\n", tail(&stdout, 600));
    if code != 0 {
        output.push_str("FAIL: tool exited non-zero\n");
        return Ok((1, output, format!("{}\n", tail(&stderr, 800))));
    }
    let invalid = || io::Error::other("could not inspect the extracted bundle");
    let receipt = smoke_inspect::inspect(&json!({
        "bundle_root": workspace.path().join("smoke"),
        "quick": options.quick,
        "scale": options.scale,
    }))
    .ok_or_else(invalid)?;
    output.push_str(receipt["stdout"].as_str().ok_or_else(invalid)?);
    let code = receipt["code"]
        .as_u64()
        .filter(|code| matches!(code, 0 | 1))
        .ok_or_else(invalid)?;
    drop(workspace);
    output.push_str(receipt["after_cleanup"].as_str().ok_or_else(invalid)?);
    Ok((code as u8, output, String::new()))
}

pub(crate) fn run(args: &[OsString]) -> Outcome {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return (0, HELP.into(), String::new());
    }
    let Some(options) = Options::parse(args) else {
        return (
            2,
            String::new(),
            format!("{HELP}error: invalid smoke arguments\n"),
        );
    };
    if !env::var_os(options.token_env).is_some_and(|value| !value.is_empty()) {
        return (
            0,
            format!(
                "SKIP: {} is not set — live smoke needs network + token.\n",
                options.token_env
            ),
            String::new(),
        );
    }
    let fallback = env::var("FIGMA_SMOKE_URL").ok();
    let Some(url) = options
        .url
        .or(fallback.as_deref())
        .filter(|url| !url.is_empty())
    else {
        return (
            2,
            String::new(),
            format!(
                "{HELP}error: --url or FIGMA_SMOKE_URL is required when a token is available\n"
            ),
        );
    };
    let temp = ["TMPDIR", "TEMP", "TMP"]
        .into_iter()
        .filter_map(env::var_os)
        .find(|path| !path.is_empty())
        .map_or_else(env::temp_dir, PathBuf::from);
    let result = temp.canonicalize().and_then(|temp| {
        let workspace = tempfile::Builder::new()
            .prefix("figma-smoke-")
            .tempdir_in(temp)?;
        extract(workspace, &options, url, cli_plan::run)
    });
    result.unwrap_or_else(|error| (1, String::new(), format!("figma-live-smoke: {error}\n")))
}

#[cfg(test)]
#[path = "cli_smoke_tests.rs"]
mod tests;
