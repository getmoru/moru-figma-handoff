use super::*;

#[test]
fn optional_metadata_preserves_pages_and_only_fetches_missing_style_nodes() {
    let mut calls = Vec::new();
    let result = collect(&json!({
        "fileKey": "FILE", "knownNodeIds": ["1:2"], "includeImageFills": true,
    }), |url| {
        let query = url.query().unwrap_or("");
        calls.push((url.path().to_owned(), query.to_owned()));
        match (url.path(), query) {
            ("/v1/files/FILE/images", "") => Err("Figma API failed (500).".into()),
            ("/v1/files/FILE/styles", "page_size=1000") => Ok(json!({
                "meta": {"styles": [{"node_id":"1-2"}], "cursor":{"after":"again"}}, "status":200,
            })),
            ("/v1/files/FILE/styles", "page_size=1000&after=again") => Ok(json!({
                "meta": {"styles": [{"node_id":"3-4"}], "cursor":{"after":"again"}},
            })),
            ("/v1/files/FILE/variables/local", "") => Err("Figma API failed (403).".into()),
            ("/v1/files/FILE/nodes", "ids=3%3A4") => Ok(json!({
                "nodes": {"3-4": {"document": {"id":"3:4"}}},
            })),
            other => panic!("unexpected offset or request {other:?}"),
        }
    }).unwrap();
    assert_eq!(calls.len(), 5);
    let receipt = &result["metadata"];
    assert_eq!(receipt["knownStyleNodeIds"], json!(["1:2"]));
    assert_eq!(receipt["styleDetails"], json!({"3:4": {"id": "3:4"}}));
    assert_eq!(
        receipt["styles"],
        json!({
            "meta": {"styles":[{"node_id":"1-2"},{"node_id":"3-4"}]}, "status":200,
        })
    );
    assert_eq!(receipt["variables"], json!({}));
    assert!(receipt["fills"].is_null());
    let warnings = receipt["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 3);
    assert_eq!(
        warnings[0],
        "Image fills fetch failed: Figma API failed (500)."
    );
    assert!(warnings[1].as_str().unwrap().contains("repeated cursor"));
    assert!(warnings[2]
        .as_str()
        .unwrap()
        .starts_with("Variables fetch skipped:"));
}

#[test]
fn unavailable_styles_do_not_prevent_variables_or_request_disabled_fills() {
    let result = collect(
        &json!({
            "fileKey":"FILE", "knownNodeIds":[], "includeImageFills":false,
        }),
        |url| match url.path() {
            "/v1/files/FILE/styles" => Err("Figma API failed (404).".into()),
            "/v1/files/FILE/variables/local" => Ok(json!({"meta": {}})),
            other => panic!("unexpected request {other}"),
        },
    )
    .unwrap();
    assert_eq!(result["metadata"]["styles"], json!({}));
    assert_eq!(result["metadata"]["variables"], json!({"meta": {}}));
    assert_eq!(
        result["metadata"]["warnings"],
        json!(["Named styles fetch failed: Figma API failed (404)."])
    );
}
