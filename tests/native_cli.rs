use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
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
fn public_smoke_runs_extractor_once_and_removes_its_workspace() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspaces = root.join("workspaces");
    fs::create_dir(&workspaces).unwrap();
    fs::write(root.join("summary.json"), minimal_summary().to_string()).unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0".to_vec();
    png.extend(4_u32.to_be_bytes());
    png.extend(3_u32.to_be_bytes());
    fs::write(root.join("frame.png"), png).unwrap();
    let fake = root.join("python3");
    fs::write(
        &fake,
        r#"#!/bin/sh
set -eu
case "$2" in
  */figma-handoff.py) ;;
  */live_smoke.py)
    test "$3" = --moru-inspect-bundle
    printf 'inspect\n' >> "$FIXTURE/calls"
    printf '{"stdout":"reference inspected\\n","code":0,"after_cleanup":"reference finished\\n"}\n'
    exit 0 ;;
  *) exit 99 ;;
esac
printf 'extract\n' >> "$FIXTURE/calls"
test "$MORU_FIGMA_USE_RUST_HTTP" = 1
test "$3 $5 $6 $7 ${9} ${10} ${11} ${12}" = '--url --name smoke --out --scale 1.0 --token-env SMOKE_FIXTURE_TOKEN'
if [ "${FAIL_EXTRACTION:-}" = 1 ]; then
    printf 'fixture error\n' >&2
    exit 17
fi
test "$#" = 12
mkdir -p "$8/smoke/summary" "$8/smoke/frames"
if [ "${REFERENCE_INSPECTION:-}" != 1 ]; then
    cp "$FIXTURE/summary.json" "$8/smoke/summary/design-summary.json"
fi
cp "$FIXTURE/frame.png" "$8/smoke/frames/fixture.png"
printf 'fixture extracted\n'
"#,
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    fs::copy(BINARY, root.join("moru-figma-handoff-native")).unwrap();
    let launcher = root.join("moru-figma-handoff");
    fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/moru-figma-handoff"),
        &launcher,
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
    let mut command = Command::new(launcher);
    command
        .args([
            "smoke",
            "--quick",
            "--scale=1",
            "--token-env=SMOKE_FIXTURE_TOKEN",
        ])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .env("TMPDIR", &workspaces)
        .env("FIXTURE", &root);
    let run = command.output().unwrap();
    assert!(run.status.success());
    assert!(String::from_utf8_lossy(&run.stdout).starts_with("SKIP: SMOKE_FIXTURE_TOKEN"));
    assert!(!root.join("calls").exists());
    let run = command
        .env("SMOKE_FIXTURE_TOKEN", "offline-fixture")
        .env("FIGMA_SMOKE_URL", "https://example.invalid/offline-fixture")
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let stdout = String::from_utf8(run.stdout).unwrap();
    assert!(stdout.starts_with("fixture extracted\n"));
    assert!(stdout.ends_with("LIVE SMOKE PASS ✅\n"));
    assert_eq!(fs::read_to_string(root.join("calls")).unwrap(), "extract\n");
    assert_eq!(fs::read_dir(&workspaces).unwrap().count(), 0);

    let run = command.env("FAIL_EXTRACTION", "1").output().unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(run.stderr, b"fixture error\n");
    assert!(run.stdout.ends_with(b"FAIL: tool exited non-zero\n"));
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "extract\nextract\n"
    );
    assert_eq!(fs::read_dir(&workspaces).unwrap().count(), 0);

    let run = command
        .env_remove("FAIL_EXTRACTION")
        .env("REFERENCE_INSPECTION", "1")
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert!(run
        .stdout
        .ends_with(b"reference inspected\nreference finished\n"));
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "extract\nextract\nextract\ninspect\n"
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
