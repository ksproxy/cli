//! The recorded answers of src/block.js, and the cases of its tests that no answer holds (CASES-rules.md).

use super::*;
use crate::allowlist::tests::as_node_gives_up;
use crate::allowlist::{decide, decide_with, marked, with_a_faulty_engine};
use crate::answers::{Thrown, check, check_marked, is_undefined};
use serde_json::json;

const NODE: &str = "block";

fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter()
        .map(|text| text.as_str().expect("a text").to_owned())
        .collect()
}

fn list(rules: &[&str]) -> Vec<String> {
    rules.iter().map(|rule| (*rule).to_owned()).collect()
}

/// The time limit is another one here (rust/DIFFERENCES.md): the text of Node.
fn as_node_says(decision: &Decision) -> Value {
    let mut value = decision.to_json();
    let reason = value["reason"]
        .as_str()
        .expect("a reason")
        .replace("than 400 ms", "than 100 ms");
    value["reason"] = reason.into();
    value
}

/// A pattern that no engine finishes in time on the arguments below.
const SLOW: &str = "regex(get .*.*.*.*.*.*.*.*.*.*.*.*[xy])";

fn slow_args() -> Vec<String> {
    vec!["get".to_owned(), "a".repeat(995)]
}

fn refusal_text(args: &[String], block: &[&str]) -> Option<String> {
    let refusal = block_refusal(args, &list(block))?;
    let value = refusal.to_json();
    assert_eq!(value["short"], "blocked");
    assert_eq!(value["blocked"], true);
    Some(value["reason"].as_str().unwrap().to_owned())
}

fn words(command: &str) -> Vec<String> {
    command
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn by_rule(at: usize, rule: &str) -> Option<String> {
    Some(format!("blocked for this target by the rule block[{at}]: {rule}"))
}

#[test]
fn a_slow_rule_counts_as_matching_and_the_text_says_why() {
    assert_eq!(
        refusal_text(&slow_args(), &["put", SLOW, "get ..."]).unwrap(),
        format!(
            "blocked for this target: the rule block[1] {SLOW} took longer than 400 ms on this command, so it counts as \
             matching"
        )
    );
    let long = format!("regex(get {}[xy])", ".*".repeat(30));
    assert_eq!(
        refusal_text(&slow_args(), &[&long]).unwrap(),
        format!(
            "blocked for this target: the rule block[0] {}… took longer than 400 ms on this command, so it counts as \
             matching",
            &long[..63]
        )
    );
    // The slow rule is noted by the base too, whatever the matcher of a kind.
    let never = |_: &[String], _: &str| false;
    let none = |_: &[String], _: &str| None;
    let refusal = block_refusal_with(&slow_args(), &list(&[SLOW]), never, none).unwrap();
    assert!(
        refusal.to_json()["reason"]
            .as_str()
            .unwrap()
            .contains(" took longer than ")
    );
    assert_eq!(refusal_text(&words("get ax"), &[SLOW]), by_rule(0, SLOW));
    assert_eq!(refusal_text(&words("get a"), &[SLOW]), None);
    // Never tried after a rule that matches.
    assert_eq!(refusal_text(&slow_args(), &["get *", SLOW]), by_rule(0, "get *"));
}

/// A panic of the engine is caught, and what is not known never opens anything: no allow rule matches, and every block
/// rule blocks.
#[test]
fn a_fault_of_the_engine_refuses_and_blocks() {
    let rule = "regex(get pods)";
    let args = words("get pods");
    let allow = Allow::Rules(list(&[rule]));
    assert!(decide(&args, &allow).is_allowed());
    assert_eq!(refusal_text(&words("get x"), &[rule]), None);
    with_a_faulty_engine(|| {
        assert!(!decide(&args, &allow).is_allowed());
        assert_eq!(match_named(&args, rule, 0), None);
        assert!(
            refusal_text(&args, &[rule])
                .unwrap()
                .ends_with("so it counts as matching")
        );
        assert!(
            refusal_text(&words("get x"), &[rule])
                .unwrap()
                .ends_with("so it counts as matching")
        );
    });
    assert!(decide(&args, &allow).is_allowed());
}

#[test]
fn a_regex_rule_is_not_tried_on_a_long_command_and_counts_as_matching() {
    let text = |at: usize, rule: &str| {
        Some(format!(
            "blocked for this target: the command is longer than 1000 characters, so the rule block[{at}] {rule} counts as \
             matching"
        ))
    };
    let one = |length: usize| vec!["a".repeat(length)];
    assert_eq!(refusal_text(&one(1001), &["put", "regex(b)"]), text(1, "regex(b)"));
    assert_eq!(refusal_text(&one(1000), &["regex(b)"]), None);
    // The joining space counts, and units of UTF-16 and not characters or bytes.
    assert_eq!(
        refusal_text(&["a".repeat(500), "b".repeat(500)], &["regex(.*b.*)"]),
        text(0, "regex(.*b.*)")
    );
    assert_eq!(refusal_text(&["é".repeat(1000)], &["regex(b)"]), None);
    assert_eq!(
        refusal_text(&["\u{1f600}".repeat(501)], &["regex(b)"]),
        text(0, "regex(b)")
    );
    assert_eq!(refusal_text(&one(5000), &["b"]), None);
    assert_eq!(
        refusal_text(&["get".to_owned(), "x".repeat(5000)], &["put", "regex(b)", "get *"]),
        text(1, "regex(b)")
    );
}

#[test]
fn a_dot_also_matches_a_line_break() {
    let kube = "regex(.*kube-system.*)";
    assert_eq!(
        refusal_text(&list(&["get", "a\nkube-system"]), &[kube]),
        by_rule(0, kube)
    );
    assert_eq!(
        refusal_text(&list(&["x\r\ny", "kube-system"]), &[kube]),
        by_rule(0, kube)
    );
    assert_eq!(
        refusal_text(&list(&["drop", "a\nb"]), &[" regex(drop .*) "]),
        by_rule(0, " regex(drop .*) ")
    );
    let allow = Allow::Rules(list(&[kube]));
    assert!(!decide(&list(&["get", "a\nkube-system"]), &allow).is_allowed());
    assert!(refusal_text(&list(&["a", "x\ny"]), &["regex(a .*|b)"]).is_some());
    assert_eq!(refusal_text(&words("a b"), &["regex(a|b)"]), None);
    // What the owner chose inside the pattern stays.
    assert_eq!(refusal_text(&list(&["x\ny"]), &["regex(x(?-s:.)y)"]), None);
}

#[test]
fn a_regex_rule_that_cannot_be_tried_counts_as_matching() {
    assert_eq!(
        refusal_text(&words("x"), &["put", "regex(()"]).unwrap(),
        "blocked for this target: the rule block[1] regex(() cannot be tried, so it counts as matching"
    );
    // The deepest rule that an inventory may hold can be tried, one that is deeper only blocks.
    let deep = |n: usize| format!("regex({}a{})", "(".repeat(n), ")".repeat(n));
    assert_eq!(refusal_text(&words("b"), &[&deep(250)]), None);
    assert_eq!(refusal_text(&words("a"), &[&deep(250)]), by_rule(0, &deep(250)));
    assert!(
        refusal_text(&words("b"), &[&deep(300)])
            .unwrap()
            .contains("cannot be tried")
    );
}

#[test]
fn the_matcher_of_a_kind_gets_only_word_rules() {
    let block = list(&["delete ...", "regex(.*--delete.*)", "regex(a.b)", "get *"]);
    let seen = std::cell::RefCell::new(Vec::new());
    let never = |_: &[String], rule: &str| {
        seen.borrow_mut().push(rule.to_owned());
        false
    };
    let none = |_: &[String], _: &str| None;
    let refusal = block_refusal_with(&words("kafka-topics --delete --topic t"), &block, never, none).unwrap();
    assert_eq!(refusal.to_json()["reason"], by_rule(1, "regex(.*--delete.*)").unwrap());
    assert_eq!(seen.take(), ["delete ..."]);
    assert_eq!(block_refusal_with(&words("x"), &block, never, none), None);
    assert_eq!(seen.take(), ["delete ...", "get *"]);
    // A kind that matches its words in capitals.
    let upper = |args: &[String], rule: &str| match_rule(&args.iter().map(|w| js::upper(w)).collect::<Vec<_>>(), rule);
    let refusal = block_refusal_with(&words("flushall"), &list(&["GET *", "FLUSHALL"]), upper, none).unwrap();
    assert_eq!(refusal.to_json()["reason"], by_rule(1, "FLUSHALL").unwrap());
    assert_eq!(
        block_refusal_with(&words("get k"), &list(&["FLUSHALL"]), upper, none),
        None
    );
    let second = |_: &[String], rule: &str| rule == "b";
    let refusal = block_refusal_with(&words("x"), &list(&["a", "b"]), second, none).unwrap();
    assert_eq!(refusal.to_json()["reason"], by_rule(1, "b").unwrap());
}

#[test]
fn stars_and_no_list() {
    for (command, rule, blocks) in [
        ("delete namespace --all", "delete namespace *", false),
        ("rm -rf", "rm *", false),
        ("delete namespace --all", "delete namespace ...", true),
        ("rm -rf", "rm ...", true),
        ("", "...", true),
        ("", "*", false),
    ] {
        assert_eq!(
            refusal_text(&words(command), &[rule]).is_some(),
            blocks,
            "{command} by {rule}"
        );
    }
    assert_eq!(refusal_text(&words("get pods"), &[]), None);
    assert_eq!(read_block(None), Ok(Vec::new()));
    assert_eq!(read_block(Some(&json!("any"))), Ok(Vec::new()));
    assert_eq!(
        read_block(Some(&json!(["a", 7]))),
        Err("a block rule must be a string".to_owned())
    );
}

/// Block wins, and a block list only narrows what the allow list gives.
#[test]
fn a_block_list_only_narrows() {
    let commands = [
        "get pods",
        "get secrets",
        "get secrets -n shop",
        "delete pod web1",
        "get pods -n kube-system",
        "logs web1",
        "",
    ];
    let allows = [
        Allow::Any,
        Allow::Rules(Vec::new()),
        Allow::Rules(list(&["get ...", "logs ..."])),
        Allow::Rules(list(&["regex(.*)"])),
    ];
    let blocks: [&[&str]; 4] = [
        &[],
        &["get secrets ...", "regex(.*kube-system.*)"],
        &["..."],
        &["delete ..."],
    ];
    let mut blocked = 0;
    for command in commands {
        let args = words(command);
        for block in blocks {
            if let Some(refusal) = block_refusal(&args, &list(block)) {
                assert!(!refusal.is_allowed());
                blocked += 1;
            } else {
                assert!(!block.contains(&"..."));
            }
        }
        for allow in &allows {
            assert_eq!(decide(&args, allow), decide_with(&args, allow, match_rule));
        }
    }
    assert_eq!(blocked, 3 + 7 + 1);
}

/// Never yes where a command of up to 4 words matches the allow rule and not the block rule.
#[test]
fn covering_is_never_said_wrongly() {
    fn grow(prefix: &[&'static str], rules: &mut Vec<Vec<String>>) {
        if !prefix.is_empty() {
            rules.push(list(prefix));
        }
        rules.push(list(&[prefix, &["..."]].concat()));
        if prefix.len() < 3 {
            for token in ["a", "-x", "*", "\\*"] {
                grow(&[prefix, &[token]].concat(), rules);
            }
        }
    }
    let mut rules = Vec::new();
    grow(&[], &mut rules);
    let mut commands = vec![Vec::new()];
    let mut from = 0;
    for _ in 0..4 {
        let to = commands.len();
        for i in from..to {
            for word in ["a", "b", "-x", "-y", "*"] {
                let mut longer: Vec<String> = commands[i].clone();
                longer.push(word.to_owned());
                commands.push(longer);
            }
        }
        from = to;
    }
    let matched: Vec<Vec<bool>> = rules
        .iter()
        .map(|rule| commands.iter().map(|c| match_rule(c, &rule.join(" "))).collect())
        .collect();
    let mut yes = 0;
    for (block, by_block) in rules.iter().zip(&matched) {
        for (allow, by_allow) in rules.iter().zip(&matched) {
            let truth = by_allow
                .iter()
                .zip(by_block)
                .all(|(allowed, blocked)| !allowed || *blocked);
            assert_eq!(rule_covers(block, allow), truth, "block {block:?}, allow {allow:?}");
            yes += usize::from(truth);
        }
    }
    assert!(yes > 500, "{yes}");
}

#[test]
fn warnings_with_the_tokens_of_a_kind() {
    let warned = |allow: &str, block: &str, tokens: &dyn Fn(&str) -> Option<Vec<String>>| {
        block_warnings_with(&Allow::Rules(list(&[allow])), &list(&[block]), tokens).len()
    };
    let lower = |rule: &str| (!rule.starts_with("regex(")).then(|| rule_tokens(&js::lower(rule)));
    assert_eq!(warned("GET key", "get *", &lower), 1);
    assert_eq!(warned("GET key", "get *", &word_tokens), 0);
    assert_eq!(
        warned("get key", "get *", &|rule: &str| (rule != "get *")
            .then(|| rule_tokens(rule))),
        0
    );
    assert_eq!(
        warned("get key", "get *", &|rule: &str| (rule != "get key")
            .then(|| rule_tokens(rule))),
        0
    );
    // Two rules with the same text cover, also when the kind does not judge them.
    assert_eq!(warned("get pods", "get pods", &|_: &str| None), 1);
    let dead = "allow[0]: this rule never allows anything: block[0] blocks every command it matches";
    let said = |allow: &str, block: &str, tokens: &dyn Fn(&str) -> Option<Vec<String>>| {
        block_warnings_with(&Allow::Rules(list(&[allow])), &list(&[block]), tokens)
    };
    assert_eq!(said("get pods", "get pods", &|_: &str| None), [dead]);
    assert_eq!(said("GET key", "get *", &lower), [dead]);
    assert_eq!(warned("regex(get .*)", " regex(get .*) ", &word_tokens), 1);
    assert_eq!(warned("regex(-x)", "*", &word_tokens), 0);
    // Not with a negative look-around: a dot reads more in a block rule, so that it matches less there.
    for rule in ["regex(get x(?!.)[\\s\\S]*)", "regex(get (?<!.)x)", "regex(get (?!a)x)"] {
        assert_eq!(warned(rule, rule, &word_tokens), 0, "{rule}");
        assert!(negative_look(rule));
    }
    assert_eq!(warned("regex(get (?=x).*)", "regex(get (?=x).*)", &word_tokens), 1);
    let rule = "regex(get x(?!.)[\\s\\S]*)";
    let args = list(&["get", "x\u{2028}"]);
    assert!(decide(&args, &Allow::Rules(list(&[rule]))).is_allowed());
    assert_eq!(block_refusal(&args, &list(&[rule])), None);
}

#[test]
fn the_trace_of_each_way_a_rule_counts_as_matching() {
    let trace = |args: &[String], block: &[&str]| {
        let refusal = marked(|| block_refusal(args, &list(block))).unwrap();
        refusal.trace().unwrap().to_json()
    };
    let without = |at: usize| json!({"by": "block", "at": at, "marks": []});
    assert_eq!(trace(&slow_args(), &["x", SLOW]), without(1));
    assert_eq!(trace(&["a".repeat(1001)], &["regex(b)"]), without(0));
    assert_eq!(trace(&words("x"), &["regex(()"]), without(0));
    assert_eq!(
        trace(&words("rm x"), &["regex(rm (x))"]),
        json!({"by": "block", "at": 0, "marks": [{"from": 0, "to": 4, "role": "block"}, {"from": 3, "to": 4, "role": "group", "g": 1}]})
    );
    // A matcher of names that gives nothing marks every word as wild.
    let refusal = marked(|| block_refusal_with(&words("rm x"), &list(&["rm *"]), match_rule, |_, _| None)).unwrap();
    assert_eq!(
        refusal.trace().unwrap().to_json()["marks"],
        json!([{"from": 0, "to": 2, "role": "wild"}, {"from": 3, "to": 4, "role": "wild"}])
    );
    assert!(
        block_refusal(&words("rm x"), &list(&["rm *"]))
            .unwrap()
            .trace()
            .is_none()
    );
}

#[test]
fn answers_as_node() {
    check(NODE, "describeBlock", |a| Ok(describe_block(&texts(&a[0])).into()));
    check(NODE, "ruleCovers", |a| {
        Ok(rule_covers(&texts(&a[0]), &texts(&a[1])).into())
    });
    check_marked(NODE, "blockRefusal", |a, is_marked| {
        let block = read_block(Some(&a[1])).map_err(Thrown::from)?;
        let args = texts(&a[0]);
        let answer = |args: &[String], block: &[String]| {
            let work = || block_refusal(args, block);
            let refusal = if is_marked { marked(work) } else { work() };
            refusal.as_ref().map(as_node_says)
        };
        Ok(as_node_gives_up(&args, &block, answer).unwrap_or_default())
    });
    check(NODE, "blockWarnings", |a| {
        // A list of mcp rules, which are objects: that kind has its own reader of a rule.
        if a[0][0].is_object() {
            return Ok(json!([]));
        }
        let allow = Allow::read(&a[0]).unwrap();
        let block = if is_undefined(&a[1]) { Vec::new() } else { texts(&a[1]) };
        Ok(block_warnings(&allow, &block).into())
    });
}
