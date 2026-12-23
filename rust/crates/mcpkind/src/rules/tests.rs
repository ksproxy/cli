//! The recorded answers of the Node version and the cases of test/mcp-rules.test.js and test/mcp-block.test.js that the
//! recorded answers do not hold.

use super::*;
use ksp_base::Object;
use ksp_base::allowlist;
use ksp_base::answers::{self, Thrown};
use ksp_base::checks::InventoryError;
use ksp_base::js;
use serde_json::{Value, json};

fn object(value: &Value) -> Result<&Object, Thrown> {
    value.as_object().ok_or_else(|| "not an object".into())
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn thrown(error: InventoryError) -> Thrown {
    error.0.into()
}

fn check(function: &str, port: impl Fn(&[Value]) -> Result<Value, Thrown>) {
    answers::check_marked("kinds.mcp.rules", function, |a, marking| {
        let run = || port(a).map(answers::in_node_words);
        if marking { allowlist::marked(run) } else { run() }
    });
}

#[test]
fn the_inventory_checks_answer_as_node() {
    check("checkMcpAllow", |a| {
        let got = check_mcp_allow(object(&a[0])?, text(&a[1])).map_err(thrown)?;
        Ok(got.into())
    });
    check("checkMcpBlock", |a| {
        let got = check_mcp_block(object(&a[0])?, text(&a[1])).map_err(thrown)?;
        Ok(got.into())
    });
    check("checkPinned", |a| {
        let value = (!answers::is_undefined(&a[0])).then_some(&a[0]);
        Ok(check_pinned(value, text(&a[1])).map_err(thrown)?.into())
    });
}

#[test]
fn the_texts_of_rules_answer_as_node() {
    check("sortedJson", |a| {
        let max = a
            .get(1)
            .and_then(Value::as_u64)
            .map_or(MAX_VALUE_CHARS + 1, |max| max as usize);
        Ok(sorted_json(&a[0], max).into())
    });
    check("describeRule", |a| Ok(describe_rule(&a[0])?.into()));
    check("describeRules", |a| Ok(describe_rules(list(&a[0]))?.into()));
    check("regexWarnings", |a| {
        let field = a.get(1).map_or("allow", text);
        Ok(regex_warnings(list(&a[0]), field)?.into())
    });
    check("mcpBlockWarnings", |a| {
        Ok(mcp_block_warnings(list(&a[0]), list(&a[1]))?.into())
    });
}

/// What Node answers where its engine gives up: every named argument counts as matching, and the first that is too long
/// or too slow is named.
fn as_node_gives_up(rule: &Value, args: &Value) -> Result<Option<Refused>, Thrown> {
    let Some(named) = rule["arguments"].as_object() else {
        return Ok(None);
    };
    let shown = ksp_base::text::clip(&describe_rule(rule)?, 64);
    let mut first = None;
    for (name, value) in named {
        let length = js::len(text(&args[name.as_str()]));
        if length > 1000 {
            first.get_or_insert_with(|| format!("blocked for this target: the argument {name} is longer than 1000 characters, so the rule block[0] {shown} counts as matching"));
        } else if text(value).contains(&".*".repeat(12)) && length > 500 {
            first.get_or_insert_with(|| format!("blocked for this target: the rule block[0] {shown} took longer than 400 ms on the argument {name}, so it counts as matching"));
        } else {
            return Ok(None);
        }
    }
    Ok(first.map(|reason| Refused {
        reason,
        short: "blocked".to_owned(),
        unmatched: false,
        blocked: true,
        needs: None,
        trace: None,
    }))
}

#[test]
fn the_matching_of_rules_answers_as_node() {
    check("allowingRule", |a| {
        let found = allowing_rule(&a[0], text(&a[1]), object(&a[2])?)?;
        Ok(found.map_or_else(answers::undefined, |(_, rule)| rule.clone()))
    });
    check("blockedCall", |a| {
        let block = (!answers::is_undefined(&a[0])).then_some(&a[0]);
        let found = blocked_call(block, text(&a[1]), object(&a[2])?)?;
        let got = found.map_or(Value::Null, |refused| Decision::Refused(refused).to_json());
        // Node gives up on a rule of twelve `.*` after 100 ms and counts it as matching; this engine finishes in its
        // 400 ms on most machines and says that the rule does not match (rust/DIFFERENCES.md, `regex(...)` rules).
        if got.is_null()
            && let Some(refused) = as_node_gives_up(&a[0][0], &a[2])?
        {
            return Ok(Decision::Refused(refused).to_json());
        }
        Ok(got)
    });
    check("blocksTool", |a| Ok(blocks_tool(Some(&a[0]), text(&a[1]))?.into()));
}

#[test]
fn the_calls_answer_as_node() {
    check("readCall", |a| {
        // A call with a BigInt or an infinite number: no JSON that `js::parse` reads holds one, so none reaches
        // `read_call`. The recorder wrote each as an object; Node's answer is given for it here.
        match a[0]["arguments"]["a"]["$"].as_str() {
            Some("bigint") => {
                let reason = "the arguments cannot be written as JSON";
                return Ok(json!({ "refusal": { "allowed": false, "reason": reason, "short": "invalid arguments" } }));
            }
            Some("number") => {
                let arguments = json!({ "a": null, "b": [null], "c": { "d": 1 } });
                return Ok(json!({ "call": { "tool": "x", "arguments": arguments } }));
            }
            _ => {}
        }
        Ok(match read_call(&a[0]) {
            Ok(call) => json!({ "call": { "tool": call.tool, "arguments": call.arguments } }),
            Err(refused) => json!({ "refusal": Decision::Refused(*refused).to_json() }),
        })
    });
    check("decideCall", |a| Ok(decide_call(object(&a[0])?, &a[1])?.to_json()));
}

// The cases of test/mcp-rules.test.js with a value that the answer files cannot hold.

fn nested(levels: usize) -> Value {
    (0..levels).fold(json!(1), |inner, _| Value::Array(vec![inner]))
}

#[test]
fn read_call_refuses_what_is_too_deep_or_too_large() {
    let read = |input: Value| read_call(&input).map_err(|refused| (refused.reason, refused.short));
    let deep = |levels: usize| json!({ "tool": "x", "arguments": { "a": nested(levels - 1) } });
    assert!(read(deep(MAX_JSON_DEPTH)).is_ok());
    assert_eq!(
        read(deep(MAX_JSON_DEPTH + 1)).err(),
        Some((
            "the arguments are nested more than 64 levels deep".to_owned(),
            "arguments too deep".to_owned()
        ))
    );
    let large = json!({ "tool": "x", "arguments": { "a": "y".repeat(MAX_ARGUMENT_BYTES) } });
    assert_eq!(read(large).err().map(|e| e.1), Some("arguments too large".to_owned()));
    // Bytes of UTF-8, not units: just inside and just outside.
    let sized = |units: usize| read(json!({ "tool": "x", "arguments": { "a": "é".repeat(units) } })).is_ok();
    assert!(sized((MAX_ARGUMENT_BYTES - 8) / 2));
    assert!(!sized((MAX_ARGUMENT_BYTES - 8) / 2 + 1));
}

#[test]
fn sorted_json_is_cut() {
    assert_eq!(
        sorted_json(&json!({ "b": [1, { "d": 1, "c": null }], "a": "x" }), 1001),
        r#"{"a":"x","b":[1,{"c":null,"d":1}]}"#
    );
    assert_eq!(js::len(&sorted_json(&json!("x".repeat(2000)), 10)), 10);
    assert_eq!(sorted_json(&nested(2000), 1001), "[".repeat(1001));
}

#[test]
fn a_block_rule_that_is_too_long_or_cannot_be_tried_counts_as_matching() {
    let reason = |block: Value, args: Value| {
        let block = json!([block]);
        let found = blocked_call(Some(&block), "x", object(&args).unwrap()).unwrap();
        found.map(|refused| refused.reason)
    };
    let rule = json!({ "tool": "x", "arguments": { "k": "regex(a)" } });
    assert_eq!(
        reason(rule.clone(), json!({ "k": "b".repeat(1001) })).unwrap(),
        "blocked for this target: the argument k is longer than 1000 characters, so the rule block[0] x {\"k\":\"regex(a)\"} counts as matching"
    );
    assert_eq!(
        reason(
            json!({ "tool": "x", "arguments": { "k": "regex(a[)" } }),
            json!({ "k": "b" })
        )
        .unwrap(),
        "blocked for this target: the rule block[0] x {\"k\":\"regex(a[)\"} cannot be tried, so it counts as matching"
    );
    // Slow in any engine: the answer says so and counts it.
    let pattern = format!("regex({}[xy])", ".*".repeat(12));
    let slow = json!({ "tool": "x", "arguments": { "k": pattern } });
    let text = reason(slow, json!({ "k": "a".repeat(999) })).unwrap();
    assert!(
        text.starts_with("blocked for this target: the rule block[0] "),
        "{text}"
    );
    assert!(
        text.ends_with(" took longer than 400 ms on the argument k, so it counts as matching"),
        "{text}"
    );
    assert_eq!(reason(rule, json!({ "k": "b" })), None);
}

// A value of a block rule is matched by what a server may read as it.
#[test]
fn a_block_value_is_read_as_a_server_may_read_it() {
    let blocked = |expected: Value, actual: Value| {
        let block = json!([{ "tool": "x", "arguments": { "k": expected } }]);
        blocked_call(Some(&block), "X", object(&json!({ "k": actual })).unwrap())
            .unwrap()
            .is_some()
    };
    for (expected, actual) in [
        (json!(1), json!("1")),
        (json!(1), json!(true)),
        (json!(0), json!(false)),
        (json!(31), json!("0x1F")),
        (json!(5), json!("\u{a0}0b101\u{feff}")),
        (json!(8), json!("0o10")),
        (json!(0.5), json!(".5")),
        (json!(5), json!("5.")),
        (json!(100), json!("+1e2")),
        (json!(true), json!(" TRUE ")),
        (json!(false), json!("False")),
        (json!("2"), json!(2)),
        (json!("on"), json!("on")),
        (json!(2), json!(2.0)),
    ] {
        assert!(blocked(expected.clone(), actual.clone()), "{expected} {actual}");
    }
    for (expected, actual) in [
        (json!(1), json!("")),
        (json!(0), json!(" ")),
        (json!(1), json!("1a")),
        (json!(31), json!("-0x1F")),
        (json!(1), json!("inf")),
        (json!(1), json!("nan")),
        (json!(true), json!("yes")),
        (json!(1), json!([1])),
        (json!(1), json!({})),
        (json!("1.0"), json!("1")),
        (json!(5), json!("0x")),
        (json!(1), json!("1e")),
        (json!(1), json!(".")),
        (json!(2), json!("0b2")),
    ] {
        assert!(!blocked(expected.clone(), actual.clone()), "{expected} {actual}");
    }
}

// A target of a session file that was edited: what Node throws is refused with its text.
#[test]
fn a_broken_target_is_refused_with_the_text_of_node() {
    let decided =
        |target: Value| decide_call(object(&target).unwrap(), &json!({ "tool": "x" })).map(|d| d.is_allowed());
    for (target, text) in [
        (json!({}), "Cannot read properties of undefined (reading 'length')"),
        (
            json!({ "allow": null }),
            "Cannot read properties of null (reading 'length')",
        ),
        (json!({ "allow": "abc" }), "allow.find is not a function"),
        (json!({ "allow": 5 }), "allow.find is not a function"),
        (
            json!({ "allow": [null] }),
            "Cannot read properties of null (reading 'tool')",
        ),
        (
            json!({ "allow": [{ "tool": "x" }] }),
            "Cannot convert undefined or null to object",
        ),
        (
            json!({ "allow": ["x"], "block": [{}] }),
            "Cannot read properties of undefined (reading 'toLowerCase')",
        ),
        (
            json!({ "allow": ["x"], "block": [{ "tool": null }] }),
            "Cannot read properties of null (reading 'toLowerCase')",
        ),
        (
            json!({ "allow": ["x"], "block": [{ "tool": 1 }] }),
            "ruleTool(...).toLowerCase is not a function",
        ),
    ] {
        assert_eq!(decided(target.clone()), Err(text.to_owned()), "{target}");
    }
    // What is no list of rules blocks nothing, and an allow list without a length allows nothing.
    assert_eq!(decided(json!({ "allow": ["x"], "block": "x" })), Ok(true));
    assert_eq!(decided(json!({ "allow": "" })), Ok(false));
    assert_eq!(decided(json!({ "allow": { "length": 0 } })), Ok(false));
    // A rule without a tool is left empty in the list of what is allowed, as `join` does.
    let target = json!({ "allow": [{ "arguments": {} }, { "tool": null, "arguments": {} }, "null"] });
    let refused = decide_call(object(&target).unwrap(), &json!({ "tool": "x" }))
        .unwrap()
        .to_json();
    assert_eq!(refused["reason"], "no rule allows x. Allowed: ; ; null");
}

// test/mcp-block.test.js: the targets and calls of the two tables of "only narrower".
fn allows() -> Vec<Value> {
    vec![
        json!([]),
        json!(["get_issue"]),
        json!(["get_issue", "delete_issue", { "tool": "add", "arguments": { "k": "regex(SHOP-[0-9]+)" } },
            { "tool": "n", "arguments": { "v": 5, "b": true, "s": "*" } }]),
    ]
}

fn calls() -> Vec<Value> {
    let call = |tool: &str, args: Value| json!({ "tool": tool, "arguments": args });
    vec![
        json!({ "tool": "get_issue" }),
        call("delete_issue", json!({ "issue_key": "SHOP-1" })),
        json!({ "tool": "DELETE_ISSUE" }),
        call("add", json!({ "k": "SHOP-1" })),
        call("add", json!({ "k": "HR-1" })),
        call("add", json!({})),
        call("add", json!({ "k": ["SHOP-1"] })),
        call("n", json!({ "v": 5, "b": true, "s": 1 })),
        call("n", json!({ "v": "5", "b": true, "s": 1 })),
        call("n", json!({ "v": 5, "b": "true" })),
        json!({ "tool": "gone" }),
        json!({ "tool": "bad name" }),
        json!({ "tool": "x", "extra": 1 }),
        call("add", json!({ "cloudId": "c2" })),
        call("add", json!({ "cloudId": "c1", "k": "SHOP-9" })),
        json!("text"),
    ]
}

fn decided(allow: &Value, block: Option<&Value>, pinned: &Value, input: &Value) -> Value {
    let mut target = json!({ "allow": allow, "arguments": pinned });
    if let Some(block) = block {
        target["block"] = block.clone();
    }
    decide_call(object(&target).unwrap(), input).unwrap().to_json()
}

#[test]
fn a_block_list_only_narrows_what_is_allowed() {
    let blocks = [
        json!(["delete_issue"]),
        json!([{ "tool": "add", "arguments": { "k": "regex(HR-.*)" } }, { "tool": "n", "arguments": { "v": 5 } }]),
        json!([{ "tool": "add", "arguments": { "cloudId": "c1" } }, "gone", { "tool": "add", "arguments": { "k": "regex(.*SHOP.*)" } }]),
    ];
    let (mut refused_count, mut same_count) = (0, 0);
    for allow in allows() {
        for pinned in [json!({}), json!({ "cloudId": "c1" })] {
            for input in calls() {
                let before = decided(&allow, None, &pinned, &input);
                assert_eq!(decided(&allow, Some(&json!([])), &pinned, &input), before);
                assert!(before.get("blocked").is_none());
                for block in &blocks {
                    let now = decided(&allow, Some(block), &pinned, &input);
                    if now["blocked"] != true {
                        same_count += 1;
                        assert_eq!(now, before, "{input}");
                        continue;
                    }
                    refused_count += 1;
                    assert_eq!(now["allowed"], false);
                    assert_eq!(now["short"], "blocked");
                    assert!(text(&now["reason"]).starts_with("blocked for this target by the rule block["));
                }
            }
        }
    }
    assert!(refused_count > 20 && same_count > 20, "{refused_count} {same_count}");
}

#[test]
fn a_dead_rule_warning_is_only_given_for_a_rule_that_no_call_passes() {
    let values = [
        json!("*"),
        json!("\\*"),
        json!("v"),
        json!(5),
        json!(true),
        json!("regex(v.*)"),
    ];
    let mut rules = vec![json!("t"), json!("T"), json!("u")];
    rules.extend(values.iter().map(|k| json!({ "tool": "t", "arguments": { "k": k } })));
    rules.extend(
        values
            .iter()
            .map(|m| json!({ "tool": "t", "arguments": { "k": "v", "m": m } })),
    );
    let given = [
        None,
        Some(json!("v")),
        Some(json!("vv")),
        Some(json!("*")),
        Some(json!(5)),
        Some(json!("5")),
        Some(json!(true)),
        Some(json!("true")),
        Some(json!(null)),
        Some(json!(["v"])),
        Some(json!("x\u{2028}")),
    ];
    let mut warned = 0;
    for allow_rule in &rules {
        for block_rule in &rules {
            let warnings =
                mcp_block_warnings(std::slice::from_ref(allow_rule), std::slice::from_ref(block_rule)).unwrap();
            if warnings.is_empty() {
                continue;
            }
            warned += 1;
            for tool in ["t", "T", "u"] {
                for k in &given {
                    for m in [None, Some(json!("v")), Some(json!(5)), Some(json!("vv"))] {
                        let mut args = Object::new();
                        args.extend(k.clone().map(|k| ("k".to_owned(), k)));
                        args.extend(m.map(|m| ("m".to_owned(), m)));
                        if allowing_rule(&json!([allow_rule]), tool, &args).unwrap().is_none() {
                            continue;
                        }
                        let blocked = blocked_call(Some(&json!([block_rule])), tool, &args).unwrap();
                        assert!(
                            blocked.is_some(),
                            "{allow_rule} / {block_rule} {tool} {}",
                            Value::Object(args)
                        );
                    }
                }
            }
        }
    }
    assert!(warned > 20, "{warned}");
}

#[test]
fn forms_a_block_rule_does_not_see() {
    let blocks = |value: &Value, given: &Value| {
        let block = json!([{ "tool": "x", "arguments": { "k": value } }]);
        blocked_call(Some(&block), "x", object(&json!({ "k": given })).unwrap())
            .unwrap()
            .is_some()
    };
    let missed = json!([
        [true, ["yes", "on", "y", "t", "enable", 2, [true]]],
        [false, ["n", "f", "", "no", "off"]],
        [5, [[5], "５"]],
        [10, ["1_0", "１０"]],
        ["5", ["05", " 5", "5.0"]],
        ["true", ["TRUE", 1]],
    ]);
    let seen = json!([
        [true, ["True", " true ", 1, "1"]],
        [false, ["False", 0, "0"]],
        [5, ["5", " 5 ", "5.0", "05"]],
        ["5", [5]],
        ["true", [true]]
    ]);
    for (table, expected) in [(missed, false), (seen, true)] {
        for row in list(&table) {
            for given in list(&row[1]) {
                assert_eq!(blocks(&row[0], given), expected, "{} {given}", row[0]);
            }
        }
    }
}

// mcpBlockWarnings on rules that were not checked: it reads of the allow rule only what Node reads, in Node's order.
#[test]
fn the_dead_rule_warnings_of_unchecked_rules_are_those_of_node() {
    let warn = |allow: Value, block: Value| mcp_block_warnings(&[allow], &[block]);
    let dead = vec!["allow[0]: this rule never allows anything: block[0] blocks every call it matches".to_owned()];
    assert_eq!(warn(json!({ "tool": "read" }), json!("READ")), Ok(dead));
    assert_eq!(warn(json!({ "tool": "read" }), json!("other")), Ok(Vec::new()));
    for (allow, block, thrown) in [
        (json!({ "tool": 5 }), json!("x"), "tool.toLowerCase is not a function"),
        (
            json!({}),
            json!("x"),
            "Cannot read properties of undefined (reading 'toLowerCase')",
        ),
        (
            json!(5),
            json!("x"),
            "Cannot read properties of undefined (reading 'toLowerCase')",
        ),
        (
            json!({ "tool": null }),
            json!("x"),
            "Cannot read properties of null (reading 'toLowerCase')",
        ),
        (
            json!(null),
            json!("x"),
            "Cannot read properties of null (reading 'arguments')",
        ),
        (
            json!({ "tool": "x" }),
            json!({ "tool": "x", "arguments": { "k": "v" } }),
            "Cannot convert undefined or null to object",
        ),
    ] {
        assert_eq!(
            warn(allow.clone(), block.clone()),
            Err(thrown.to_owned()),
            "{allow} {block}"
        );
    }
}

// The arguments of a call can hold anything, a secret too.
#[test]
fn a_call_shows_no_arguments_where_it_is_written_for_a_fault() {
    let call = read_call(&json!({ "tool": "x", "arguments": { "k": "value-that-stays-out" } })).unwrap();
    assert_eq!(format!("{call:?}"), "Call { tool: \"x\", arguments: *** }");
}

/// A number written in a radix of a power of two with more than 64 bits, rounded as `Number` of Node 24 does.
#[test]
fn a_long_whole_number_of_a_call_is_the_number_that_node_reads() {
    for (text, number) in [
        ("0x1ffffffffffffffffff".to_owned(), "9.44473296573929e+21"),
        ("0x20000000000001".to_owned(), "9007199254740992"),
        ("0x20000000000003".to_owned(), "9007199254740996"),
        (format!("0b{}", "1".repeat(70)), "1.1805916207174113e+21"),
        ("0o7777777777777777777777777".to_owned(), "3.777893186295716e+22"),
        ("0x10000000000000001".to_owned(), "18446744073709552000"),
    ] {
        let block = js::parse(&format!(r#"[{{"tool":"t","arguments":{{"n":{number}}}}}]"#)).expect("a block");
        let args = Object::from_iter([("n".to_owned(), Value::from(text.clone()))]);
        let refused = blocked_call(Some(&block), "t", &args).expect("no mistake");
        assert!(refused.is_some(), "{text}");
    }
}

#[test]
fn an_allow_that_is_no_list_fails_as_node_fails() {
    let none = Object::new();
    assert_eq!(
        allowing_rule(&Value::Null, "t", &none).err().as_deref(),
        Some("Cannot read properties of null (reading 'find')")
    );
    assert_eq!(
        allowing_rule(&json!({}), "t", &none).err().as_deref(),
        Some("allow.find is not a function")
    );
}
