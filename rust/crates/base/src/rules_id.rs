//! src/rules-id.js: the version id of the rules of a target, and the place of the rule that decided a call, as the log
//! keeps them. `rulesId` itself is not here yet: it needs a sha256 package.

use crate::js;
use serde_json::Value;

/// The length of a version id: the first hex characters of the sha256.
pub const ID_LENGTH: usize = 16;

/// ruleAt of a call that a reviewer approved.
pub const REVIEW_AT: &str = "review";

/// Whether a text is a version id.
pub fn is_rules_id(text: &str) -> bool {
    text.len() == ID_LENGTH && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A value as JSON with the keys of every object sorted, whatever their order in the file, and nothing cut.
pub fn canonical_json(value: &Value) -> String {
    match value {
        Value::Array(items) => format!("[{}]", items.iter().map(canonical_json).collect::<Vec<_>>().join(",")),
        Value::Object(object) => {
            let mut entries: Vec<_> = object.iter().collect();
            entries.sort_by(|(a, _), (b, _)| js::compare_units(a, b));
            let written = entries.iter().map(|(key, value)| {
                format!(
                    "{}:{}",
                    js::stringify(&Value::from(key.as_str())),
                    canonical_json(value)
                )
            });
            format!("{{{}}}", written.collect::<Vec<_>>().join(","))
        }
        other => js::stringify(other),
    }
}

/// The block list as it is hashed: a list, empty when the target has none.
pub fn block_list(block: &Value) -> Value {
    if block.is_array() {
        block.clone()
    } else {
        Value::Array(Vec::new())
    }
}

/// The rule that decided a call, from the decision of its kind, or None when the decision says nothing that fits:
/// `allow[N]`, `block[N]`, `any`, `programs`, `none`, `check allow[N]`, `check` or `reader`.
pub fn rule_at_of(decision: &Value, allow: &Value) -> Option<String> {
    let Some(trace) = decision
        .get("trace")
        .filter(|trace| trace.is_object() || trace.is_array())
    else {
        if decision.get("allowed") != Some(&Value::Bool(true)) {
            return Some("check".into());
        }
        let rule = decision.get("rule")?;
        if rule == "any" {
            return Some("any".into());
        }
        let index = allow.as_array()?.iter().position(|allowed| allowed == rule)?;
        return Some(format!("allow[{index}]"));
    };
    let by = trace.get("by").and_then(Value::as_str)?;
    let at = trace
        .get("at")
        .and_then(Value::as_f64)
        .filter(|at| at.fract() == 0.0 && *at >= 0.0);
    let index = at.map(js::number_text);
    match (by, index) {
        ("allow" | "block", Some(index)) => Some(format!("{by}[{index}]")),
        ("check", None) => Some("check".into()),
        ("check", Some(index)) => Some(format!("check allow[{index}]")),
        ("any" | "programs" | "none" | "reader", _) => Some(by.into()),
        _ => None,
    }
}

/// The list ("allow" or "block") and the index that a ruleAt names, or None for a form with no index.
pub fn rule_at_place(rule_at: &str) -> Option<(&'static str, u32)> {
    // /^(allow|block|check allow)\[(\d{1,6})\]$/
    let (name, rest) = rule_at.split_once('[')?;
    let digits = rest.strip_suffix(']')?;
    let number = (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    let list = match name {
        "allow" | "check allow" => "allow",
        "block" => "block",
        _ => return None,
    };
    Some((list, digits.parse().ok().filter(|_| number)?))
}

/// The SHA-256 of `data`, for every part that needs one. It waits for the package: until then it fails, and never gives
/// a value that is not the hash.
pub fn sha256(data: &[u8]) -> Result<[u8; 32], &'static str> {
    let _ = data;
    Err("SHA-256 waits for its package")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;
    use serde_json::json;

    // undefined, which the answer files write as an object, is nothing here.
    fn plain(value: &Value) -> Value {
        match value {
            _ if answers::is_undefined(value) => Value::Null,
            Value::Array(items) => items.iter().map(plain).collect(),
            Value::Object(object) => object
                .iter()
                .map(|(k, v)| (k.clone(), plain(v)))
                .collect::<crate::Object>()
                .into(),
            other => other.clone(),
        }
    }

    #[test]
    fn answers_as_node() {
        answers::check(
            "rules-id",
            "canonicalJson",
            |a| Ok(canonical_json(&plain(&a[0])).into()),
        );
        answers::check("rules-id", "blockList", |a| Ok(block_list(&a[0])));
        answers::check("rules-id", "ruleAtOf", |a| {
            Ok(rule_at_of(&a[0], a.get(1).unwrap_or(&Value::Null)).map_or(Value::Null, Into::into))
        });
        answers::check("rules-id", "ruleAtPlace", |a| {
            Ok(a[0]
                .as_str()
                .and_then(rule_at_place)
                .map_or(Value::Null, |(list, index)| json!({"list": list, "index": index})))
        });
    }

    // test/rules-id.test.js
    #[test]
    fn keys_are_sorted_as_javascript_sorts_them() {
        assert_eq!(
            canonical_json(&json!({"b": 1, "a": {"d": [true, null], "c": "x"}})),
            r#"{"a":{"c":"x","d":[true,null]},"b":1}"#
        );
        // By UTF-16 units: a pair of surrogates comes before U+FF00.
        assert_eq!(
            canonical_json(&json!({"\u{ff00}": 1.0, "😀": 2, "10": 3, "9": 4})),
            "{\"10\":3,\"9\":4,\"😀\":2,\"\u{ff00}\":1}"
        );
        assert!(is_rules_id("2e6b9305782fadf2"));
        for no in [
            "2e6b9305782fadf",
            "2e6b9305782fadf2a",
            "2E6B9305782FADF2",
            "2e6b9305782fadfg",
        ] {
            assert!(!is_rules_id(no), "{no}");
        }
    }

    #[test]
    fn a_decision_names_its_rule() {
        let traced = |by: &str, at: Value| json!({"allowed": false, "trace": {"by": by, "at": at}});
        for (decision, allow, want) in [
            (traced("allow", json!(3)), json!([]), Some("allow[3]")),
            (traced("block", json!(0)), json!([]), Some("block[0]")),
            (traced("check", json!(2)), json!([]), Some("check allow[2]")),
            (traced("check", Value::Null), json!([]), Some("check")),
            (traced("any", Value::Null), json!([]), Some("any")),
            (traced("programs", Value::Null), json!([]), Some("programs")),
            (traced("none", Value::Null), json!([]), Some("none")),
            (traced("reader", Value::Null), json!([]), Some("reader")),
            (traced("other", Value::Null), json!([]), None),
            (traced("allow", Value::Null), json!([]), None),
            (traced("block", json!(-1)), json!([]), None),
            (traced("allow", json!(1.5)), json!([]), None),
            (
                json!({"allowed": true, "rule": "b"}),
                json!(["a", "b"]),
                Some("allow[1]"),
            ),
            (json!({"allowed": true, "rule": "any"}), json!("any"), Some("any")),
            (json!({"allowed": true, "rule": "c"}), json!(["a", "b"]), None),
            (json!({"allowed": true, "rule": "c"}), json!("any"), None),
            (json!({"allowed": false, "reason": "x"}), json!(["a"]), Some("check")),
            (
                json!({"allowed": true, "rule": "a", "trace": null}),
                json!(["a"]),
                Some("allow[0]"),
            ),
        ] {
            assert_eq!(rule_at_of(&decision, &allow).as_deref(), want, "{decision}");
        }
    }

    #[test]
    fn a_rule_at_names_a_place() {
        assert_eq!(rule_at_place("allow[3]"), Some(("allow", 3)));
        assert_eq!(rule_at_place("block[12]"), Some(("block", 12)));
        assert_eq!(rule_at_place("check allow[0]"), Some(("allow", 0)));
        for other in [
            "check block[1]",
            "allow[]",
            "allow[-1]",
            "allow[+1]",
            "allow[1234567]",
            " allow[1]",
            "any",
            "check",
            "review",
        ] {
            assert_eq!(rule_at_place(other), None, "{other}");
        }
    }
}
