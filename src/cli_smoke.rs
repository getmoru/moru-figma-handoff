//! owner: live smoke orchestration; allowed imports: process, temporary files,
//! offline smoke inspector and Python-compatible text; forbidden imports: HTTP
//! and persistent storage; callers/tests: public launcher and offline smoke CLI
//! fixtures; verification: skip, extraction, inspection and cleanup.
use crate::{python_json::Number, smoke_inspect, text::Text};
use serde_json::{json, Value};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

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
            let (key, attached) = arg
                .split_once('=')
                .map_or((arg, None), |(key, value)| (key, Some(value)));
            if !matches!(key, "--url" | "--scale" | "--token-env") {
                return None;
            }
            let value = match attached {
                Some(value) => value,
                None => {
                    let value = args.next()?.to_str()?;
                    if value.starts_with('-') {
                        return None;
                    }
                    value
                }
            };
            match key {
                "--url" => options.url = Some(value),
                "--scale" => {
                    options.scale = Text::py_strip(value).parse::<f64>().ok()?;
                    if !options.scale.is_finite() {
                        return None;
                    }
                }
                "--token-env" => {
                    if value.is_empty()
                        || !value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        return None;
                    }
                    options.token_env = value;
                }
                _ => return None,
            }
        }
        Some(options)
    }
}

fn python(root: &Path, script: &str) -> Command {
    let mut command = Command::new("python3");
    command
        .arg("-B")
        .arg(root.join("scripts/figma-handoff").join(script))
        .env("MORU_FIGMA_USE_RUST_HTTP", "1");
    command
}

fn tail(bytes: &[u8], limit: usize) -> io::Result<String> {
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    let normalized = Text::universal_newlines(text);
    let trimmed = Text::py_strip(&normalized);
    let start = trimmed
        .char_indices()
        .rev()
        .nth(limit - 1)
        .map_or(0, |(i, _)| i);
    Ok(trimmed[start..].to_owned())
}

fn inspect(root: &Path, bundle: &Path, options: &Options<'_>, scale: &str) -> io::Result<Value> {
    if let Some(receipt) = smoke_inspect::inspect(
        &json!({"bundle_root": bundle, "quick": options.quick, "scale": options.scale}),
    ) {
        return Ok(receipt);
    }
    let result = python(root, "live_smoke.py")
        .arg("--moru-inspect-bundle")
        .arg(bundle)
        .arg(if options.quick { "1" } else { "0" })
        .arg(scale)
        .stderr(Stdio::inherit())
        .output()?;
    if !result.status.success() {
        return Err(io::Error::other("bundle inspection failed"));
    }
    serde_json::from_slice(&result.stdout).map_err(io::Error::other)
}

fn extract(
    root: &Path,
    workspace: tempfile::TempDir,
    options: &Options<'_>,
    url: &str,
) -> io::Result<u8> {
    let scale = Number::float(options.scale);
    let mut command = python(root, "figma-handoff.py");
    command
        .args(["--url", url, "--name", "smoke", "--out"])
        .arg(workspace.path())
        .args(["--scale", &scale, "--token-env", options.token_env]);
    if !options.quick {
        command.arg("--export-assets");
    }
    let result = command.stdin(Stdio::inherit()).output()?;
    let out = tail(&result.stdout, 600)?;
    let err = tail(&result.stderr, 800)?;
    writeln!(io::stdout().lock(), "{out}")?;
    if !result.status.success() {
        writeln!(io::stderr().lock(), "{err}")?;
        writeln!(io::stdout().lock(), "FAIL: tool exited non-zero")?;
        return Ok(1);
    }
    let receipt = inspect(root, &workspace.path().join("smoke"), options, &scale)?;
    let invalid = || io::Error::other("invalid bundle inspection receipt");
    let output = receipt["stdout"].as_str().ok_or_else(invalid)?;
    let after = receipt["after_cleanup"].as_str().ok_or_else(invalid)?;
    let code = receipt["code"]
        .as_u64()
        .filter(|code| matches!(code, 0 | 1))
        .ok_or_else(invalid)?;
    io::stdout().lock().write_all(output.as_bytes())?;
    drop(workspace);
    io::stdout().lock().write_all(after.as_bytes())?;
    Ok(code as u8)
}

fn native(root: &Path, args: &[OsString]) -> Option<io::Result<u8>> {
    let options = Options::parse(args)?;
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(env::var_os)
        .find(|value| !value.is_empty());
    let explicit_encoding = env::var_os("PYTHONIOENCODING").is_some()
        || env::var_os("PYTHONUTF8").is_some_and(|value| value == "0");
    let utf8_locale = locale.is_none_or(|value| {
        let locale = value.to_string_lossy().to_ascii_uppercase();
        matches!(locale.as_str(), "C" | "POSIX")
            || locale.ends_with("UTF-8")
            || locale.ends_with("UTF8")
    });
    if explicit_encoding || !utf8_locale {
        return None;
    }
    if !env::var_os(options.token_env).is_some_and(|value| !value.is_empty()) {
        return Some(
            writeln!(
                io::stdout().lock(),
                "SKIP: {} is not set — live smoke needs network + token.",
                options.token_env
            )
            .map(|()| 0),
        );
    }
    let fallback = env::var("FIGMA_SMOKE_URL").ok();
    let url = options
        .url
        .or(fallback.as_deref())
        .filter(|url| !url.is_empty())?;
    let temp = ["TMPDIR", "TEMP", "TMP"]
        .into_iter()
        .filter_map(env::var_os)
        .find(|path| !path.is_empty())
        .map_or_else(env::temp_dir, std::path::PathBuf::from)
        .canonicalize()
        .ok()?;
    let workspace = tempfile::Builder::new()
        .prefix("figma-smoke-")
        .tempdir_in(temp)
        .ok()?;
    // After allocation, a failure can only inspect the existing bundle or exit.
    Some(extract(root, workspace, &options, url))
}

pub(crate) fn run(args: &[OsString]) -> u8 {
    let Some((root, args)) = args.split_first() else {
        return 2;
    };
    let root = Path::new(root);
    if !root.is_absolute() {
        return 2;
    }
    let result =
        native(root, args).unwrap_or_else(|| Err(python(root, "live_smoke.py").args(args).exec()));
    result.unwrap_or_else(|error| {
        let _ = writeln!(io::stderr().lock(), "figma-live-smoke: {error}");
        1
    })
}
