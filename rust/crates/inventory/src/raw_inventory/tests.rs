// test/inventory-targets.test.js: odd JSON. The texts nested 20,000 deep are refused by `js::parse` before they come
// here (DIFFERENCES.md).

use super::*;
use ksp_base::js;
use serde_json::json;

fn list(items: Vec<&Value>) -> Value {
    Value::Array(items.into_iter().cloned().collect())
}

#[test]
fn odd_json_gives_the_items_of_its_places_and_never_fails() {
    // The text, what `raw_items` gives for ssh, and what the places of the two forms give when that is something else.
    for (text, items, at_forms) in [
        ("null", json!([]), None),
        ("7", json!([]), None),
        (r#""ssh""#, json!([]), None),
        (r#"[{"ssh": [1]}]"#, json!([]), None),
        ("{}", json!([]), None),
        (r#"{"targets": [{"ssh": [1]}]}"#, json!([]), None),
        (r#"{"ssh": [1, null], "targets": null}"#, json!([1, null]), None),
        (r#"{"ssh": 5, "targets": {"ssh": [2, "x"]}}"#, json!([2, "x"]), None),
        (r#"{"targets": {"ssh": [3]}, "ssh": [1, 2]}"#, json!([1, 2, 3]), None),
        (r#"{"target": {"ssh": [1]}}"#, json!([1]), Some(json!([]))),
        (
            r#"{"Targets": {"ssh": [1]}, "targets": {"ssh": [2]}, "x": {"ssh": 3}}"#,
            json!([1, 2]),
            Some(json!([2])),
        ),
        (
            r#"{"target": {"ssh": [1]}, "ssh": [2]}"#,
            json!([2, 1]),
            Some(json!([2])),
        ),
        (
            r#"{"target": {"target": {"ssh": [1]}}, "x": [{"ssh": [1]}]}"#,
            json!([]),
            None,
        ),
        (
            r#"{"__proto__": {"ssh": [1], "targets": {"ssh": [1]}}}"#,
            json!([1]),
            Some(json!([])),
        ),
    ] {
        let raw = js::parse(text).expect("JSON");
        assert_eq!(list(raw_items(&raw, "ssh")), items, "{text}");
        assert_eq!(
            list(raw_items_of_forms(&raw, "ssh")),
            at_forms.unwrap_or(items),
            "{text}"
        );
        assert!(raw.is_object() || forward_items(&raw, "ssh").is_empty(), "{text}");
    }
}
