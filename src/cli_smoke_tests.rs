use super::*;
use std::fs;

#[test]
fn smoke_checks_the_single_extraction_and_cleans_up_on_success_and_mismatch() {
    let parent = tempfile::tempdir().unwrap();
    let source = "https://www.figma.com/design/FILE/Fixture?node-id=1-2";
    let options = Options {
        url: Some(source),
        token_env: "FIXTURE_TOKEN",
        quick: true,
        scale: 2.0,
    };
    for (width, code, verdict) in [
        (8_u32, 0, "LIVE SMOKE PASS"),
        (16, 1, "frame scale mismatch"),
    ] {
        let workspace = tempfile::tempdir_in(parent.path().canonicalize().unwrap()).unwrap();
        let path = workspace.path().to_owned();
        let (observed_code, stdout, stderr) = extract(workspace, &options, source, |args| {
            assert_eq!(args[5], path);
            assert_eq!(&args[6..], ["--scale", "2", "--token-env", "FIXTURE_TOKEN"]);
            let root = path.join("smoke");
            fs::create_dir_all(root.join("summary")).unwrap();
            fs::create_dir_all(root.join("frames")).unwrap();
            let summary = crate::figma_summary::build(&json!({
                "documents": {"1:2":{
                    "id":"1:2","type":"FRAME","name":"Fixture",
                    "absoluteBoundingBox":{"x":0,"y":0,"width":4,"height":3}
                }},
                "flow_edges":[], "file_styles":{}, "component_index":{},
                "image_paths":{"1:2":"frames/fixture.png"}, "named_styles":[],
                "style_node_details":{}, "variables":{}, "warnings":[],
                "file_key":"FILE", "start_node_id":"1:2", "source_url":source,
                "generated_at":"2026-12-05T00:00:00+00:00"
            }))
            .unwrap();
            fs::write(
                root.join("summary/design-summary.json"),
                summary.to_string(),
            )
            .unwrap();
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0".to_vec();
            png.extend(width.to_be_bytes());
            png.extend(6_u32.to_be_bytes());
            fs::write(root.join("frames/fixture.png"), png).unwrap();
            (0, "fixture extracted\n".into(), String::new())
        })
        .unwrap();
        assert_eq!(observed_code, code, "{stdout}");
        assert!(stdout.starts_with("fixture extracted\n"));
        assert!(stdout.contains(verdict), "{stdout}");
        assert!(stderr.is_empty());
        assert!(!path.exists());
    }
}
