use super::*;
use std::sync::Mutex;
use url::Url;

#[derive(Default)]
struct Fixture {
    calls: Mutex<Vec<String>>,
}

impl Transport for Fixture {
    fn json(&self, url: Url) -> Result<Value, String> {
        self.calls.lock().unwrap().push(url.path().to_owned());
        match url.path() {
            "/v1/files/FILE/nodes" => Ok(json!({"nodes":{"1:2":{"document":{
                "id":"1:2","type":"FRAME","name":"Fixture",
                "absoluteBoundingBox":{"x":0,"y":0,"width":4,"height":3},
                "description":"x".repeat(1024 * 1024),
                "children":[{"id":"1:3","type":"VECTOR","name":"Icon"}],
            }}}})),
            "/v1/files/FILE/styles" => Ok(json!({"meta":{"styles":[]}})),
            "/v1/files/FILE/variables/local" => Err("Figma API failed (403).".into()),
            "/v1/files/FILE/images" => Ok(json!({"meta":{"images":{}}})),
            "/v1/images/FILE" => {
                let ids = url.query_pairs().find(|(key, _)| key == "ids").unwrap().1;
                let mut images = serde_json::Map::new();
                for id in ids.split(',') {
                    images.insert(id.into(), json!("https://cdn.example/fixture"));
                }
                Ok(json!({"images": images}))
            }
            other => panic!("unexpected fixture endpoint {other}"),
        }
    }
    fn image(&self, url: Url, path: &Path, format: &str) -> Result<(), String> {
        assert_eq!(url.host_str(), Some("cdn.example"));
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0".to_vec();
        png.extend_from_slice(&8_u32.to_be_bytes());
        png.extend_from_slice(&6_u32.to_be_bytes());
        let bytes = if format == "svg" {
            b"<svg/>".as_slice()
        } else {
            &png
        };
        fs::write(path, bytes).map_err(|error| error.to_string())
    }
}

#[test]
fn live_execution_writes_complete_schema_native_frames_assets_and_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("fixture");
    let fixture = Fixture::default();
    let plan = json!({"fileKey":"FILE", "startNodeId":"1:2", "outputDir":root,
        "format":"png", "scale":2.0, "maxFlowDepth":2, "exportAssets":true, "images":true});
    let (code, out, error) = execute(
        &plan,
        &Value::Null,
        true,
        "2026-12-05T00:00:00+00:00",
        &fixture,
    )
    .unwrap();
    assert_eq!(code, 0, "{error}");
    assert!(error.is_empty(), "{error}");
    assert!(out.contains("1 rendered frame files") && out.contains("1 rendered asset files"));
    let data: Value =
        serde_json::from_slice(&fs::read(root.join("summary/design-summary.json")).unwrap())
            .unwrap();
    assert_eq!(data["screens"][0]["imagePath"], "frames/fixture__1-2.png");
    assert_eq!(
        data["assetCandidates"][0]["assetPath"],
        "assets/icon__1-3.svg"
    );
    assert_eq!(data["layoutNodes"].as_array().unwrap().len(), 2);
    assert!(data["warnings"][0]
        .as_str()
        .unwrap()
        .contains("cannot read /variables/local"));
    assert!(root.join("raw/image-fills.json").is_file());
    assert!(root.join("raw/asset-image-response-svg.json").is_file());
    assert!(root.join("summary/design-handoff.md").is_file());
    assert!(root.join("manifest.json").is_file());
    assert_eq!(
        fixture
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|path| *path == "/v1/images/FILE")
            .count(),
        2
    );
}
