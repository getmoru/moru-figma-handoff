//! owner: publish the prepared Figma bundle files beneath an opened directory;
//! allowed imports: bundle projection, descriptor-relative I/O, and JSON;
//! forbidden imports: network, credentials, and subprocesses;
//! callers/tests: native CLI and offline bundle publication fixtures;
//! verification: exact output, unsupported input, and symlink rejection.
use crate::{
    bundle_directory::BundleDirectory, figma_bundle_file::BundleFile, figma_bundle_manifest,
};
use serde_json::{json, Value};
use std::{io, path::Path};

pub(super) fn write_bundle(text: &str) -> Value {
    let Some(input) = serde_json::from_str::<Value>(text).ok() else {
        return json!({"unsupported": true});
    };
    let Some(root) = input["bundle_root"].as_str().map(Path::new) else {
        return json!({"unsupported": true});
    };
    let Some(prepared) = figma_bundle_manifest::prepare(text, true) else {
        return json!({"unsupported": true});
    };
    let (Some(summary), Some(markdown), Some(manifest)) = (
        prepared["summary_json"].as_str(),
        prepared["markdown"].as_str(),
        prepared["manifest_json"].as_str(),
    ) else {
        return json!({"unsupported": true});
    };
    let result = publish(root, summary, markdown, manifest);
    match result {
        Ok(()) => json!({"problems": prepared["problems"]}),
        Err(_) => json!({"error": "Could not write Figma bundle files."}),
    }
}

fn publish(root: &Path, summary: &str, markdown: &str, manifest: &str) -> io::Result<()> {
    let root = BundleDirectory::open_directory(root)
        .ok_or_else(|| io::Error::other("invalid bundle directory"))?;
    let dir = BundleDirectory::open_relative_result(
        &root,
        c"summary",
        libc::O_RDONLY | libc::O_DIRECTORY,
    )?;
    BundleFile::replace(&dir, c"design-summary.json", summary)?;
    BundleFile::replace(&dir, c"design-handoff.md", markdown)?;
    BundleFile::replace(&root, c"manifest.json", manifest)
}
