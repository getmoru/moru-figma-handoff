use super::*;
use crate::smoke_workspace::SmokeWorkspace;

#[test]
fn figma_frames_checks_nested_and_normalized_relative_paths() {
    let scratch = SmokeWorkspace::figma(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let root = scratch.path();
    let nested = root.join("frames/nested");
    std::fs::create_dir_all(&nested).unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0".to_vec();
    png.extend(4_u32.to_be_bytes());
    png.extend(3_u32.to_be_bytes());
    std::fs::write(nested.join("screen.png"), png).unwrap();
    std::fs::write(nested.join("bad.png"), b"invalid").unwrap();
    let mut request = json!({
        "bundle_root": root,
        "frames": ["frames/nested/screen.png", "frames/nested/bad.png"],
        "screens": [{"id": "nested", "imagePath": "./frames//nested/./screen.png",
                     "width": 1, "height": 1}],
        "scale": 1.0,
    });
    let mismatch = "frame scale mismatch for nested: actual=(4, 3) expected=(1, 1)";
    assert_eq!(
        analyze(&request, false),
        Some(json!({"failures": ["invalid PNG: bad.png", mismatch]}))
    );

    std::os::unix::fs::symlink(&nested, root.join("frames/link")).unwrap();
    for bad in [
        "/frames/nested/screen.png",
        "frames/nested/../nested/screen.png",
        "frames/link/screen.png",
    ] {
        request["screens"][0]["imagePath"] = json!(bad);
        assert_eq!(analyze(&request, false), None, "{bad}");
    }
}

#[test]
fn figma_frames_discovery_treats_regular_file_containers_as_empty() {
    let scratch = SmokeWorkspace::figma(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let root = scratch.path();
    for name in ["frames", "assets"] {
        std::fs::write(root.join(name), b"not a directory").unwrap();
    }
    let request = json!({"bundle_root": root, "discover": true, "screens": [], "scale": 1.0});
    assert_eq!(
        analyze(&request, false),
        Some(
            json!({"frames": [], "failures": ["no frame PNG downloaded"],
                        "svg_count": 0, "png_count": 0})
        )
    );
}

#[test]
fn figma_frames_preserves_legacy_json_validation() {
    let scratch = SmokeWorkspace::figma(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let mut request = json!({"bundle_root": scratch.path(), "frames": [], "scale": 1.0});
    let no_frames = "no frame PNG downloaded";
    let expected = Some(json!({"failures": [no_frames]}));
    for screens in [json!(false), json!(""), json!({}), json!(-0.0)] {
        request["screens"] = screens;
        assert_eq!(analyze(&request, false), expected);
    }

    request["screens"] = json!([
        {"imagePath": 42}, {"imagePath": true}, {"imagePath": ["frame.png"]},
        {"imagePath": {"path": "frame.png"}}
    ]);
    assert_eq!(analyze(&request, false), expected);

    request["screens"] = json!([
        {"id": 42, "imagePath": "frames/number.png"},
        {"id": false, "imagePath": "frames/bool.png"}
    ]);
    let numeric_id = "screen dimensions unavailable for scale check: 42";
    let boolean_id = "screen dimensions unavailable for scale check: False";
    assert_eq!(
        analyze(&request, false),
        Some(json!({"failures": [no_frames, numeric_id, boolean_id]}))
    );

    request["screens"] = json!(true);
    assert_eq!(analyze(&request, false), None);
}

#[test]
fn figma_frames_handles_null_screens_and_boolean_dimensions() {
    let scratch = SmokeWorkspace::figma(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let root = scratch.path();
    std::fs::create_dir(root.join("frames")).unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0".to_vec();
    png.extend(3_u32.to_be_bytes());
    png.extend(2_u32.to_be_bytes());
    std::fs::write(root.join("frames/screen.png"), png).unwrap();
    let mut request = json!({
        "bundle_root": root,
        "frames": ["frames/screen.png"],
        "screens": null,
        "scale": 2.0,
    });
    assert_eq!(analyze(&request, false), Some(json!({"failures": []})));

    request["screens"] = json!([
        {"id": "screen", "imagePath": "frames/screen.png", "width": true, "height": false}
    ]);
    let mismatch = "frame scale mismatch for screen: actual=(3, 2) expected=(2, 0)";
    assert_eq!(
        analyze(&request, false),
        Some(json!({"failures": [mismatch]}))
    );
}
