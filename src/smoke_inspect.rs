//! owner: local smoke diagnostics; allowed imports: local read-only access,
//! schema and frame checks; forbidden imports: network or writes;
//! callers/tests: smoke runner and fixtures; verification: report and PNG scale.
use crate::{
    bundle_directory::BundleDirectory,
    figma_coverage::FigmaCoverage,
    figma_frames,
    figma_validation::FigmaValidation,
    figma_validation_report::FigmaReport,
    python_json::{PythonJson, Value},
    python_text::PythonUtf8,
    text::Text,
};
use serde_json::{json, Value as Json};
use std::{io::Read, os::unix::fs::MetadataExt, path::Path};

pub(crate) fn inspect(input: &Json) -> Option<Json> {
    let root = Path::new(input.get("bundle_root")?.as_str()?);
    let quick = input.get("quick")?.as_bool()?;
    let scale = input.get("scale")?.as_f64()?;
    if !root.is_absolute() || root.parent().is_none() || root.canonicalize().ok()? != root {
        return None;
    }
    let summary = read_summary(root)?;
    let problems = FigmaValidation::validate(&summary)?;
    let coverage = FigmaCoverage::compute(&summary)?;
    let report = FigmaReport::render(&coverage, &problems)?;
    let screens = summary.get("screens").map_or_else(
        || Some(json!([])),
        |value| serde_json::from_str(&PythonJson::render(value, false, false)?).ok(),
    )?;
    let frames = figma_frames::analyze(
        &json!({"bundle_root": root, "scale": scale, "screens": screens, "discover": true}),
        true,
    )?;
    let mut failures = Vec::new();
    if !problems.is_empty() {
        let messages = Value::Array(problems.into_iter().map(Value::String).collect());
        failures.push(format!(
            "schema violations: {}",
            PythonJson::repr(&messages)
        ));
    }
    for failure in frames["failures"].as_array()? {
        failures.push(failure.as_str()?.to_owned());
    }
    let svg = frames["svg_count"].as_u64()?;
    if !quick && svg == 0 {
        failures.push("no vector SVG assets exported (asset split broken?)".into());
    }
    coverage_failures(&coverage, quick, &mut failures)?;
    let stdout = format!(
        "{report}\nframes={} (for example: {}) assets: svg={svg} png={}\n",
        frames["frames"].as_array()?.len(),
        frames["sample"].as_str()?,
        frames["png_count"].as_u64()?,
    );
    let after_cleanup = if failures.is_empty() {
        "LIVE SMOKE PASS ✅\n".into()
    } else {
        format!("LIVE SMOKE FAILURES:\n - {}\n", failures.join("\n - "))
    };
    Some(
        json!({"stdout": stdout, "code": u8::from(!failures.is_empty()), "after_cleanup": after_cleanup}),
    )
}

fn read_summary(root: &Path) -> Option<Value> {
    const LIMIT: u64 = crate::MAX_HANDOFF_BYTES as u64;
    let dir = BundleDirectory::open_directory(root)?;
    let summary =
        BundleDirectory::open_relative(&dir, c"summary", libc::O_RDONLY | libc::O_DIRECTORY)?;
    let file = BundleDirectory::open_relative(&summary, c"design-summary.json", libc::O_RDONLY)?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != metadata.len() {
        return None;
    }
    let text = Text::universal_newlines(PythonUtf8::decode(&bytes).ok()?);
    PythonJson::parse(&text)
}

fn coverage_failures(coverage: &Value, quick: bool, failures: &mut Vec<String>) -> Option<()> {
    let count = |value: &Value| PythonJson::string(value).parse::<u64>().ok();
    if count(&coverage["screens"])? > 0 && count(&coverage["layoutNodes"]["total"])? == 0 {
        failures.push("layout coverage is empty for a non-empty handoff".into());
    }
    let fills = count(&coverage["assets"]["imageFillTotal"])?;
    let recovered = count(&coverage["assets"]["imageFillWithPath"])?;
    if !quick && fills > 0 && recovered < fills {
        let percent = u128::from(recovered) * 100 / u128::from(fills);
        failures.push(format!(
            "image-fill recovery {recovered}/{fills} ({percent}%) < 100%"
        ));
    }
    Some(())
}
