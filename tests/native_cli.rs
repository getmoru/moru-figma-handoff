use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
};

const BINARY: &str = env!("CARGO_BIN_EXE_moru-figma-handoff-native");

#[test]
fn native_summary_matches_reference_bundles() {
    for (name, fixture) in [
        (
            "visual fidelity",
            include_str!("fixtures/visual-fidelity.json"),
        ),
        (
            "component catalog",
            include_str!("fixtures/component-catalog.json"),
        ),
        (
            "asset inventory",
            include_str!("fixtures/asset-inventory.json"),
        ),
        (
            "component blueprints",
            include_str!("fixtures/component-blueprints.json"),
        ),
    ] {
        let fixture: Value = serde_json::from_str(fixture).unwrap();
        let mut child = Command::new(BINARY)
            .arg("--figma-summary")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        serde_json::to_writer(&mut input, &fixture["input"]).unwrap();
        drop(input);
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success(), "{name}: {result:?}");
        let summary: Value = serde_json::from_slice(&result.stdout).unwrap();
        let expected = fixture["expected"].as_object().unwrap();
        assert_eq!(summary.as_object().unwrap().len(), expected.len(), "{name}");
        for (field, expected) in expected {
            assert_eq!(&summary[field], expected, "{name}: {field}");
        }
    }
}

#[test]
fn extract_plan_preserves_target_and_does_not_need_python_or_credentials() {
    let result = Command::new(BINARY)
        .args([
            "extract",
            "--url",
            "https://www.figma.com/design/FILE/Example?node-id=3-4",
            "--name",
            "Mobile 화면",
            "--out",
            "./bundles/",
            "--no-images",
            "--export-assets",
            "--max-assets=7",
            "--dry-run",
        ])
        .env_clear()
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let plan: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        plan,
        json!({
            "fileKey": "FILE", "startNodeId": "3:4", "outputDir": "bundles/mobile",
            "images": false, "format": "png", "scale": 2.0, "maxFlowDepth": 4,
            "timeout": 60, "exportAssets": true, "maxAssets": 7
        })
    );
}

#[test]
fn validation_distinguishes_valid_schema_bad_schema_and_unreadable_json() {
    let directory =
        std::env::temp_dir().join(format!("moru-figma-native-cli-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("summary.json");
    let mut summary = minimal_summary();
    for (expected, content, fragment) in [
        (0, summary.to_string(), "No Schema Violations"),
        (
            1,
            {
                summary["schemaVersion"] = json!(0);
                summary.to_string()
            },
            "schemaVersion invalid",
        ),
        (2, "{".into(), "cannot read summary"),
    ] {
        fs::write(&path, content).unwrap();
        let result = Command::new(BINARY)
            .arg("validate")
            .arg(&path)
            .env_clear()
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(expected));
        let bytes = if expected == 2 {
            result.stderr
        } else {
            result.stdout
        };
        assert!(String::from_utf8(bytes).unwrap().contains(fragment));
    }
    fs::remove_file(path).unwrap();
    fs::remove_dir(directory).unwrap();
}

#[test]
fn bundle_projection_is_available_without_a_python_process() {
    let mut command = Command::new(BINARY)
        .arg("--bundle-prepare")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .env_clear()
        .spawn()
        .unwrap();
    let request = json!({
        "summary": minimal_summary(), "warnings": ["fixture warning"],
        "arguments": {"format": "png", "scale": 2.0, "maxFlowDepth": 4,
          "images": true, "includeImageFills": false, "exportAssets": false}
    });
    command
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let result = command.wait_with_output().unwrap();
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["manifest"]["schemaVersion"], 4);
    assert_eq!(report["problems"], json!([]));
    let summary: Value = serde_json::from_str(report["summary_json"].as_str().unwrap()).unwrap();
    assert_eq!(summary["warnings"], json!(["fixture warning"]));
    let markdown = report["markdown"].as_str().unwrap();
    assert!(markdown.starts_with("# Figma Handoff\n"));
    assert!(markdown.ends_with("\n## Warnings\n\n- fixture warning\n"));
}

#[test]
fn bundle_writer_refuses_a_symlinked_summary_directory() {
    let temp = tempfile::tempdir().unwrap();
    let temp = temp.path().canonicalize().unwrap();
    let root = temp.join("bundle");
    let outside = temp.join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("summary")).unwrap();
    let request = json!({
        "bundle_root": root, "summary": minimal_summary(), "warnings": [],
        "arguments": {"format": "png", "scale": 2.0, "maxFlowDepth": 4,
          "images": true, "includeImageFills": false, "exportAssets": false}
    });
    let mut child = Command::new(BINARY)
        .arg("--bundle-write")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .env_clear()
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(receipt["error"], "Could not write Figma bundle files.");
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    assert!(!root.join("manifest.json").exists());
}

#[test]
fn smoke_projection_checks_frame_headers_without_python() {
    let directory = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("moru-figma-native-smoke-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    fs::create_dir(directory.join("summary")).unwrap();
    fs::create_dir(directory.join("frames")).unwrap();
    fs::write(
        directory.join("summary/design-summary.json"),
        minimal_summary().to_string(),
    )
    .unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0".to_vec();
    png.extend(4_u32.to_be_bytes());
    png.extend(3_u32.to_be_bytes());
    fs::write(directory.join("frames/fixture.png"), png).unwrap();
    let mut command = Command::new(BINARY)
        .arg("--smoke-inspect")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .env_clear()
        .spawn()
        .unwrap();
    let request = json!({"bundle_root": directory, "quick": true, "scale": 1.0});
    command
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let result = command.wait_with_output().unwrap();
    fs::remove_dir_all(directory).unwrap();
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["code"], 0);
    assert!(report["stdout"]
        .as_str()
        .unwrap()
        .contains("frames=1 (for example: (4, 3))"));
}

#[test]
fn packaged_commands_run_offline_without_python_or_source_scripts() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspaces = root.join("workspaces");
    let empty_path = root.join("empty-path");
    fs::create_dir(&workspaces).unwrap();
    fs::create_dir(&empty_path).unwrap();
    let summary = root.join("summary.json");
    fs::write(&summary, minimal_summary().to_string()).unwrap();
    fs::copy(BINARY, root.join("moru-figma-handoff-native")).unwrap();
    let launcher = root.join("moru-figma-handoff");
    fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/moru-figma-handoff"),
        &launcher,
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
    let command = || {
        let mut command = Command::new(&launcher);
        command
            .env_clear()
            .env("PATH", &empty_path)
            .env("TMPDIR", &workspaces);
        command
    };
    let run = command()
        .args([
            "extract",
            "--file-key",
            "FILE",
            "--node-id",
            "1:2",
            "--dry-run",
        ])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&run.stdout).unwrap()["startNodeId"],
        "1:2"
    );
    let run = command()
        .args(["extract", "--file-key", "FILE", "--node-id", "1:2"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("FIGMA_TOKEN"),
        "{run:?}"
    );
    let run = command().arg("validate").arg(summary).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("No Schema Violations"));
    let run = command()
        .args(["smoke", "--quick", "--token-env=SMOKE_FIXTURE_TOKEN"])
        .output()
        .unwrap();
    assert!(run.status.success());
    assert!(String::from_utf8_lossy(&run.stdout).starts_with("SKIP: SMOKE_FIXTURE_TOKEN"));
    let run = command()
        .args(["smoke", "--url", "https://example.invalid/invalid-target"])
        .env("FIGMA_TOKEN", "synthetic-unused-token")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert!(
        run.stdout.ends_with(b"FAIL: tool exited non-zero\n"),
        "{run:?}"
    );
    assert_eq!(fs::read_dir(&workspaces).unwrap().count(), 0);
}

#[test]
fn native_http_refuses_unsafe_origins_without_output_or_secret_echo() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("image.png");
    let requests = [
        json!({"mode":"api", "url":"https://external.invalid/v1/files/test",
            "timeout":1, "retries":0, "token":"synthetic-secret-marker"}),
        json!({"mode":"asset", "url":"https://127.0.0.1/image.png",
            "timeout":1, "retries":0, "output":path, "format":"png", "maxBytes":64}),
    ];
    for request in &requests {
        let mut child = Command::new(BINARY)
            .arg("--figma-request")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        assert!(result.stderr.is_empty());
        let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(receipt["error"].is_string());
        assert!(!String::from_utf8_lossy(&result.stdout).contains("synthetic-secret-marker"));
    }
    assert!(!path.exists());
}

fn minimal_summary() -> Value {
    json!({
        "schemaVersion": 4, "meta": {"fileKey": "fixture", "startNodeId": "1:2", "generatedAt": "now"},
        "screens": [], "flowEdges": [], "flowInteractions": [],
        "designTokens": {"colorStyles": [], "textStyles": [], "effectStyles": [],
                         "variables": {"variables": [], "collections": []}},
        "components": [], "componentBlueprints": [], "colors": [], "gradients": [],
        "textStyles": [], "textRuns": [], "effects": [], "layoutMetrics": {}, "layoutNodes": [],
        "assetCandidates": [], "assetInventory": [], "warnings": [], "implementationInventory": {}
    })
}
