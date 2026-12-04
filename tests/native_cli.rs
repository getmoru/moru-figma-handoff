use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

const BINARY: &str = env!("CARGO_BIN_EXE_moru-figma-handoff-native");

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
