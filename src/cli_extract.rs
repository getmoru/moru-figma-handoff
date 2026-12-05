//! owner: native live extraction from Figma through local bundle publication;
//! allowed imports: extraction phases, environment token lookup and bundle I/O;
//! forbidden imports: credential files, subprocesses and provider mutation;
//! callers/tests: extract, smoke and synthetic provider fixtures;
//! verification: complete offline bundle including frames and optional assets.
use crate::{
    figma_bundle_file::BundleFile,
    figma_bundle_output,
    figma_extract_options::Plan,
    figma_flow::{metadata, FigmaFlow},
    figma_http::session::FigmaSession,
    figma_render::Renderer,
    figma_summary,
    figma_transport::Transport,
};
use serde_json::{json, Value};
use std::{
    env,
    ffi::CStr,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn run(plan: &Plan) -> (u8, String, String) {
    let Some(token) = env::var(&plan.token_env)
        .ok()
        .filter(|token| !token.is_empty())
    else {
        return (
            2,
            String::new(),
            format!(
                "ERROR: Set {} before running this command.\n",
                plan.token_env
            ),
        );
    };
    let result = serde_json::from_str::<Value>(&plan.output)
        .map_err(|_| "invalid extraction plan".into())
        .and_then(|settings| {
            let transport = FigmaSession::new(
                &token,
                settings["timeout"].as_u64().ok_or("invalid timeout")?,
            );
            let now = utc_timestamp().ok_or("could not read the UTC time")?;
            execute(
                &settings,
                &plan.source_url,
                plan.include_image_fills,
                &now,
                &transport,
            )
        });
    result.unwrap_or_else(|error| (1, String::new(), format!("ERROR: {error}\n")))
}

fn execute(
    plan: &Value,
    source_url: &Value,
    include_fills: bool,
    now: &str,
    transport: &dyn Transport,
) -> Result<(u8, String, String), String> {
    let key = plan["fileKey"].as_str().ok_or("missing file key")?;
    let start = plan["startNodeId"].as_str().ok_or("missing start node")?;
    let format = plan["format"].as_str().ok_or("missing format")?;
    let scale = plan["scale"].as_f64().ok_or("missing scale")?;
    let depth = plan["maxFlowDepth"].as_u64().ok_or("missing flow depth")?;
    let output = Path::new(plan["outputDir"].as_str().ok_or("missing output path")?);
    let root = workspace(output, plan["exportAssets"] == true)?;
    let renderer = Renderer {
        transport,
        key,
        root: &root,
    };
    let raw = root.join("raw");
    let flow = FigmaFlow::fetch(key, start, depth, |url| transport.json(url))?;
    write(&raw, c"nodes.json", &flow["raw"])?;
    let documents = flow["documents"]
        .as_object()
        .ok_or("invalid Figma document inventory")?;
    let mut warnings = receipt_warnings(&flow);
    if !documents.contains_key(start) {
        let mut stderr: String = warnings
            .iter()
            .map(|warning| format!("WARNING: {warning}\n"))
            .collect();
        stderr.push_str(&format!("ERROR: Figma start node {start} was not fetched. Raw node response was written to {}.\n",
            output.join("raw/nodes.json").display()));
        return Ok((1, String::new(), stderr));
    }
    let frames = if plan["images"] == true {
        renderer.frames(documents, format, scale, &mut warnings)?
    } else {
        Default::default()
    };
    let metadata = extraction_metadata(key, documents, include_fills, &raw, transport)?;
    warnings.extend(receipt_warnings(&metadata));
    let mut summary = figma_summary::build(&json!({
        "documents":documents, "flow_edges":flow["edges"], "file_styles":flow["styles"], "component_index":flow["componentIndex"],
        "image_paths":frames, "named_styles":metadata["styles"], "style_node_details":metadata["styleDetails"],
        "variables":metadata["variables"], "warnings":warnings,
        "file_key":key, "start_node_id":start, "source_url":source_url, "generated_at":now,
    })).ok_or("could not generate the Figma design summary")?;
    let arguments = json!({"format":format, "scale":scale, "maxFlowDepth":depth,
        "images":plan["images"], "includeImageFills":include_fills, "exportAssets":plan["exportAssets"]});
    let mut assets = 0;
    if plan["exportAssets"] == true {
        publish(&root, &summary, &arguments, &warnings)?;
        let rows = summary["assetCandidates"]
            .as_array_mut()
            .ok_or("invalid render candidates")?;
        let cap = plan["maxAssets"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok());
        let paths = renderer.assets(rows, scale, cap, &mut warnings)?;
        assets = paths.len();
        for row in rows {
            if let Some(path) = row["id"].as_str().and_then(|id| paths.get(id)) {
                row["assetPath"] = path.clone();
            }
        }
    }
    let problems = publish(&root, &summary, &arguments, &warnings)?;
    Ok(report(
        output,
        frames.len(),
        assets,
        warnings.len(),
        problems,
    ))
}

fn extraction_metadata(
    key: &str,
    documents: &serde_json::Map<String, Value>,
    include_fills: bool,
    raw: &Path,
    transport: &dyn Transport,
) -> Result<Value, String> {
    let input = json!({"fileKey":key, "includeImageFills":include_fills,
        "knownNodeIds":documents.keys().collect::<Vec<_>>()});
    let mut result = metadata::collect(&input, |url| transport.json(url))?["metadata"].take();
    let mut details = serde_json::Map::new();
    for id in result["knownStyleNodeIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if let Some(document) = documents.get(id) {
            details.insert(id.to_owned(), document.clone());
        }
    }
    if let Some(fetched) = result["styleDetails"].as_object() {
        details.extend(fetched.clone());
    }
    result["styleDetails"] = Value::Object(details);
    if !result["fills"].is_null() {
        write(raw, c"image-fills.json", &result["fills"])?;
    }
    write(raw, c"styles.json", &result["styles"])?;
    write(raw, c"variables.json", &result["variables"])?;
    write(raw, c"style-nodes.json", &result["styleDetails"])?;
    Ok(result)
}

fn receipt_warnings(receipt: &Value) -> Vec<String> {
    receipt["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn workspace(output: &Path, assets: bool) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(|err| err.to_string())?;
    let root = output.canonicalize().map_err(|err| err.to_string())?;
    let dirs = ["raw", "frames", "summary", "assets"];
    for leaf in &dirs[..if assets { 4 } else { 3 }] {
        let path = root.join(leaf);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let info = path.symlink_metadata().map_err(|err| err.to_string())?;
                if !info.is_dir() {
                    return Err(format!("Invalid Figma bundle subdirectory {leaf}."));
                }
            }
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(root)
}

fn write(dir: &Path, filename: &CStr, value: &Value) -> Result<(), String> {
    BundleFile::write_json(dir, filename, value).map_err(|err| err.to_string())
}

fn publish(
    root: &Path,
    summary: &Value,
    arguments: &Value,
    warnings: &[String],
) -> Result<usize, String> {
    let result = figma_bundle_output::write_bundle(
        &json!({"bundle_root":root, "summary":summary, "arguments":arguments, "warnings":warnings})
            .to_string(),
    );
    result["problems"].as_array().map(Vec::len).ok_or_else(|| {
        result["error"]
            .as_str()
            .unwrap_or("could not render the Figma bundle")
            .into()
    })
}

fn report(
    root: &Path,
    frames: usize,
    assets: usize,
    warnings: usize,
    problems: usize,
) -> (u8, String, String) {
    let mut out = format!("Created Figma handoff bundle: {}\n", root.display());
    for name in ["design-handoff.md", "design-summary.json"] {
        out.push_str(&format!(
            "- {}\n",
            root.join("summary").join(name).display()
        ));
    }
    for (directory, count, label) in [("frames", frames, "frame"), ("assets", assets, "asset")] {
        if count != 0 {
            out.push_str(&format!(
                "- {} ({count} rendered {label} files)\n",
                root.join(directory).display()
            ));
        }
    }
    if warnings != 0 {
        out.push_str(&format!("Warnings: {warnings}. See design-handoff.md.\n"));
    }
    let error = if problems == 0 {
        String::new()
    } else {
        format!("WARNING: design-summary.json failed {problems} schema check(s).\n")
    };
    (0, out, error)
}

fn utc_timestamp() -> Option<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let seconds = libc::time_t::try_from(now.as_secs()).ok()?;
    let mut date = std::mem::MaybeUninit::uninit();
    let date = unsafe { libc::gmtime_r(&seconds, date.as_mut_ptr()).as_ref()? };
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:06}+00:00",
        date.tm_year + 1900,
        date.tm_mon + 1,
        date.tm_mday,
        date.tm_hour,
        date.tm_min,
        date.tm_sec,
        now.subsec_micros()
    ))
}

#[cfg(test)]
#[path = "cli_extract_tests.rs"]
mod tests;
