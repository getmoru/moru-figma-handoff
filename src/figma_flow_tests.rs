use super::*;

#[test]
fn follows_unique_targets_in_order_and_keeps_document_metadata() {
    let mut calls = Vec::new();
    let result = FigmaFlow::fetch("fixture/key", "1:2", 3, |url| {
        assert!(url.path().contains("fixture%2Fkey"));
        let ids = url.query_pairs().find(|(k, _)| k == "ids").unwrap().1.into_owned();
        calls.push(ids.clone());
        match ids.as_str() {
            "1:2" => Ok(json!({"nodes":{"1-2":{"document":{"id":"1-2","name":"Start",
                "children":[{"id":"3-4","interactions":[{"destinationId":"5-6"},{"destinationId":"5:6"}]}]},
                "styles":{"4-2":{"name":"Paint"}},"components":{"7:2":{"name":"Widget"}}}}})),
            "5:6" => Ok(json!({"nodes":{"5:6":{"document":{"id":"5:6","transitionNodeID":"1:2"}}}})),
            _ => panic!("unexpected fetch"),
        }
    }).unwrap();
    assert_eq!(calls, ["1:2", "5:6"]);
    assert_eq!(result["raw"].as_array().unwrap().len(), 2);
    assert_eq!(result["documents"]["1:2"]["name"], "Start");
    assert_eq!(result["styles"]["4:2"]["name"], "Paint");
    assert_eq!(
        result["componentIndex"]["components"]["7:2"]["name"],
        "Widget"
    );
    assert_eq!(
        result["edges"],
        json!([
            {"fromNodeId":"3:4","fromName":"","toNodeId":"5:6"},
            {"fromNodeId":"5:6","fromName":"","toNodeId":"1:2"}
        ])
    );
}

#[test]
fn batches_count_ids_and_measure_percent_encoded_query_bytes() {
    let endpoint = Url::parse("https://api.figma.com/v1/nodes").unwrap();
    let ids: Vec<_> = (0..205).map(|n| format!("{n}:1")).collect();
    assert_eq!(batches(&ids, &endpoint).len(), 3);
    let urls = batches(&vec!["a+%".repeat(250); 5], &endpoint);
    assert!(urls.len() > 1);
    assert!(urls.iter().all(|url| url.query().unwrap().len() <= 7000));
}
