//! src/rules-id.js: the version id of the rules of a target, and the place of the rule that decided a call, as the log
//! keeps them.

use crate::js;
use serde_json::Value;
use sha2::{Digest, Sha256};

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

/// The SHA-256 of `data`, for every part that needs one. It does not fail: the result is kept for the callers that
/// were written while it waited for its package.
pub fn sha256(data: &[u8]) -> Result<[u8; 32], &'static str> {
    Ok(Sha256::digest(data).into())
}

/// What is hashed for the version id of the rules of a target of a kind (its key, such as ssh).
pub fn rules_id_text(kind: &str, allow: Option<&Value>, block: Option<&Value>) -> String {
    let block = block_list(block.unwrap_or(&Value::Null));
    let allow = allow.cloned().unwrap_or(Value::Null);
    canonical_json(&Value::Array(vec![kind.into(), allow, block]))
}

/// The version id of the rules of a target: the first `ID_LENGTH` hex characters of the SHA-256 of `rules_id_text`.
/// Always Some: None was the answer while SHA-256 waited for its package.
pub fn rules_id(kind: &str, allow: Option<&Value>, block: Option<&Value>) -> Option<String> {
    sha256(rules_id_text(kind, allow, block).as_bytes())
        .ok()
        .map(|hash| id_of_hash(&hash))
}

/// `targetRulesId`: the id of a target object, from its `allow` and `block`.
pub fn target_rules_id(kind: &str, target: &crate::Object) -> Option<String> {
    rules_id(kind, target.get("allow"), target.get("block"))
}

fn id_of_hash(hash: &[u8; 32]) -> String {
    hash.iter()
        .take(ID_LENGTH / 2)
        .map(|byte| format!("{byte:02x}"))
        .collect()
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

    // The texts are those of src/rules-id.js for the 40 recorded calls of rulesId; their SHA-256 gives the recorded ids.
    #[test]
    fn the_hashed_text_is_that_of_node() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/rules-id-texts.json");
        let cases = js::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
        let cases = cases.as_array().unwrap();
        assert_eq!(cases.len(), 40);
        for case in cases {
            let arg = |i: usize| {
                case["a"]
                    .get(i)
                    .filter(|value| !answers::is_undefined(value))
                    .map(plain)
            };
            let kind = case["a"][0].as_str().unwrap();
            let got = rules_id_text(kind, arg(1).as_ref(), arg(2).as_ref());
            assert_eq!(got, case["text"].as_str().unwrap(), "{}", case["a"]);
        }
    }

    #[test]
    fn the_ids_are_those_of_node() {
        let id = |id: Option<String>| Ok(id.map_or(Value::Null, Into::into));
        answers::check("rules-id", "rulesId", |a| {
            let arg = |i: usize| a.get(i).filter(|value| !answers::is_undefined(value)).map(plain);
            id(rules_id(a[0].as_str().unwrap(), arg(1).as_ref(), arg(2).as_ref()))
        });
        answers::check("rules-id", "targetRulesId", |a| {
            let target = plain(&a[1]);
            id(target_rules_id(a[0].as_str().unwrap(), target.as_object().unwrap()))
        });
    }

    // The examples of FIPS 180: no bytes, one block, two blocks.
    #[test]
    fn sha256_is_the_hash_of_the_standard() {
        let hex = |data: &[u8]| {
            sha256(data)
                .unwrap()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        for (data, hash) in [
            ("", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ] {
            assert_eq!(hex(data.as_bytes()), hash, "{data:?}");
        }
    }
}
