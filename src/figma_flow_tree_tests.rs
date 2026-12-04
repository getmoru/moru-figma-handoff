use super::collect_rows;
use serde_json::json;

#[test]
fn flow_tree_discovers_nested_transitions_in_preorder_with_normalization() {
    let document = json!({
        "id": "1-1",
        "name": "홈 화면",
        "type": "FRAME",
        "transitionNodeID": "1:1",
        "reactions": [
            {
                "actions": [
                    {"destinationId": "2-1"},
                    {"destinationId": "2:1"},
                    {"customDestinationNodeId": "I3-4;5-6"},
                    {"destinationId": "not-a-node"}
                ]
            },
            {
                "action": {
                    "nested": {"destinationNodeID": "2:2"}
                }
            }
        ],
        "children": [
            {
                "id": "",
                "name": "Unnamed Wrapper",
                "transitionNodeID": "9:9",
                "children": [
                    {
                        "id": "1:2",
                        "name": "CTA",
                        "reactions": [
                            {"action": {"destinationId": "4-1"}}
                        ]
                    }
                ]
            },
            "ignored-non-object",
            {
                "id": "1:3",
                "reactions": [
                    {"action": {"destinationId": {"destinationId": "4:2"}}}
                ]
            }
        ]
    });

    let edges = collect_rows(&document);
    assert_eq!(
        edges,
        json!([
            {"fromNodeId": "1:1", "fromName": "홈 화면", "toNodeId": "2:1"},
            {"fromNodeId": "1:1", "fromName": "홈 화면", "toNodeId": "I3:4;5:6"},
            {"fromNodeId": "1:1", "fromName": "홈 화면", "toNodeId": "2:2"},
            {"fromNodeId": "1:2", "fromName": "CTA", "toNodeId": "4:1"},
            {"fromNodeId": "1:3", "fromName": "", "toNodeId": "4:2"}
        ])
        .as_array()
        .unwrap()
        .to_owned()
    );
}

#[test]
fn flow_tree_accepts_unicode_digits_and_ignores_non_object_children() {
    let non_ascii_id = json!({
        "id": "1:1",
        "reactions": [{"action": {"destinationId": "١-٢"}}]
    });
    assert_eq!(collect_rows(&non_ascii_id)[0]["toNodeId"], "١:٢");

    let non_ascii_key = json!({
        "id": "1:1",
        "목적지": "2:1"
    });
    assert!(collect_rows(&non_ascii_key).is_empty());

    let bad_children = json!({
        "id": "1:1",
        "children": {"id": "1:2"}
    });
    assert!(collect_rows(&bad_children).is_empty());

    assert!(collect_rows(&json!([])).is_empty());
}
