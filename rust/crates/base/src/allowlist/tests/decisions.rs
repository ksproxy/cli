use super::{rules, words};
use crate::allowlist::*;
use serde_json::json;

/// A pattern that no engine finishes in time on the arguments below.
pub const SLOW: &str = "regex(get .*.*.*.*.*.*.*.*.*.*.*.*[xy])";

pub fn slow_args() -> Vec<String> {
    vec!["get".to_owned(), "a".repeat(995)]
}

pub fn refused(decision: Decision) -> Refused {
    match decision {
        Decision::Refused(refused) => refused,
        Decision::Allowed { rule, .. } => panic!("allowed by {rule}"),
    }
}

pub fn allowed_by(rule: &str) -> Decision {
    Decision::Allowed {
        rule: rule.to_owned(),
        trace: None,
    }
}

/// A check that refuses the word "secrets" unless a rule names it.
fn secrets_check(args: &[String], named: &[bool], _: Option<&str>) -> Option<Refusal> {
    let at = args.iter().position(|arg| arg == "secrets")?;
    (!named[at]).then(|| Refusal::new("secrets are closed", "secrets closed"))
}

fn pass(_: &[String], _: &[bool], _: Option<&str>) -> Option<Refusal> {
    None
}

#[test]
fn the_list_of_a_target() {
    assert_eq!(Allow::read(&json!("any")), Ok(Allow::Any));
    assert_eq!(Allow::read(&json!(["a", "b ..."])), Ok(rules(&["a", "b ..."])));
    for wrong in [json!("all"), json!(null), json!({}), json!(["a", 7])] {
        assert!(Allow::read(&wrong).is_err(), "{wrong}");
    }
}

#[test]
fn rules_that_are_too_deep_are_a_plain_mistake() {
    let deep = |n: usize| format!("regex({}a{})", "(".repeat(n), ")".repeat(n));
    assert_eq!(validate_rule(&deep(250)), Ok(()));
    let mistake = validate_rule(&deep(251)).unwrap_err();
    assert!(
        mistake.starts_with("regex does not compile: Invalid regular expression: /((("),
        "{mistake}"
    );
    assert!(
        mistake.ends_with("/: more than 250 groups inside each other"),
        "{mistake}"
    );
    // The deepest one works also with what ksproxy puts around it. Past 199 groups the naming does not count its ways, as
    // in Node, so it names nothing.
    let named = |n: usize| {
        let rule = format!("regex({}get{} x)", "(?:".repeat(n), ")".repeat(n));
        match_named(&words("get x"), &rule, 0)
    };
    assert_eq!(named(199), Some(vec![true, true]));
    assert_eq!(named(200), Some(vec![false, false]));
    assert_eq!(named(250), Some(vec![false, false]));
}

#[test]
fn a_slow_rule_matches_nothing_and_the_refusal_says_so() {
    let slow = refused(decide(&slow_args(), &rules(&[SLOW])));
    assert_eq!(slow.short, "regex rule too slow");
    assert!(slow.unmatched);
    assert_eq!(
        slow.reason,
        format!(
            "not on the allowlist for this target. Allowed: {SLOW}. The rule {SLOW} took longer than 400 ms on this \
             command, so it was treated as not matching"
        )
    );
    assert_eq!(match_named(&slow_args(), SLOW, 0), None);
    // A later rule may still allow it.
    assert_eq!(
        decide_named(&slow_args(), &rules(&[SLOW, "get ..."]), pass),
        allowed_by("get ...")
    );
    let named = refused(decide_named(&slow_args(), &rules(&["put", SLOW]), pass));
    assert_eq!((named.short.as_str(), named.unmatched), ("regex rule too slow", true));
    // Without marks and with them it is one decision.
    assert_eq!(
        marked(|| decide(&slow_args(), &rules(&[SLOW]))).trace().unwrap().by,
        "none"
    );
    // After a slow match the next one works.
    assert!(decide(&words("get ax"), &rules(&[SLOW])).is_allowed());
}

#[test]
fn a_command_over_1000_units_matches_no_regex_rule() {
    let args = |length: usize| vec!["get".to_owned(), "y".repeat(length - 4)];
    assert!(match_rule(&args(1000), "regex(get y+)"));
    assert!(!match_rule(&args(1001), "regex(get y+)"));
    assert!(match_rule(&args(1001), "get *"));
    // Units of UTF-16: an emoji is two.
    assert!(match_rule(&["\u{1f600}".repeat(500)], "regex(.*)"));
    assert!(!match_rule(&["\u{1f600}".repeat(501)], "regex(.*)"));
}

#[test]
fn any_names_nothing_and_the_check_decides() {
    let seen = std::cell::RefCell::new(Vec::new());
    let check = |args: &[String], named: &[bool], rule: Option<&str>| {
        seen.borrow_mut().push((named.to_vec(), rule.map(str::to_owned)));
        secrets_check(args, named, rule)
    };
    assert_eq!(decide_named(&words("get pods"), &Allow::Any, check), allowed_by("any"));
    assert_eq!(seen.take(), [(vec![false, false], None)]);
    let refusal = decide_named(&words("get secrets"), &Allow::Any, check);
    assert_eq!(
        refusal.to_json(),
        json!({"allowed": false, "reason": "secrets are closed", "short": "secrets closed"})
    );
    let needs = |_: &[String], _: &[bool], _: Option<&str>| Some(Refusal::new("r", "s").needs("set x"));
    assert_eq!(
        decide_named(&words("x"), &Allow::Any, needs).to_json(),
        json!({"allowed": false, "reason": "r", "short": "s", "needs": "set x"})
    );
}

#[test]
fn a_rule_whose_check_refuses_is_passed_over() {
    let args = words("get secrets");
    for list in [["get *", "get secrets"], ["get secrets", "get *"]] {
        assert_eq!(
            decide_named(&args, &rules(&list), secrets_check),
            allowed_by("get secrets")
        );
    }
    let regex = "regex(get secrets)";
    assert_eq!(
        decide_named(&args, &rules(&["get pods", regex]), secrets_check),
        allowed_by(regex)
    );
    let seen = std::cell::RefCell::new(Vec::new());
    let check = |_: &[String], named: &[bool], rule: Option<&str>| {
        seen.borrow_mut().push((rule.unwrap().to_owned(), named.to_vec()));
        Some(Refusal::new(format!("refused by {}", rule.unwrap()), "closed"))
    };
    let refusal = refused(decide_named(&args, &rules(&["get *", "put *", "..."]), check));
    assert_eq!(
        (refusal.reason.as_str(), refusal.unmatched),
        ("refused by get *", false)
    );
    // A rule that does not match is never checked, and there is no last check with nothing named.
    let expected = [
        ("get *".to_owned(), vec![true, false]),
        ("...".to_owned(), vec![false, false]),
    ];
    assert_eq!(seen.take(), expected);
}

#[test]
fn without_a_rule_the_check_with_nothing_named_then_the_refusal_of_decide() {
    for list in [&["get *"][..], &["put *"], &[]] {
        let refusal = refused(decide_named(&words("get secrets"), &rules(list), secrets_check));
        assert_eq!(
            (refusal.short.as_str(), refusal.unmatched),
            ("secrets closed", false),
            "{list:?}"
        );
    }
    for (args, list) in [
        (words("put x"), &["get *", "regex(list .*)"][..]),
        (words("put"), &[]),
        (slow_args(), &[SLOW]),
    ] {
        let expected = decide(&args, &rules(list));
        assert!(refused(expected.clone()).unmatched);
        assert_eq!(decide_named(&args, &rules(list), pass), expected);
    }
}

#[test]
fn the_ways_of_a_rule_are_tried_in_order() {
    let rule = "regex(\\S+ /logs-old|DELETE \\S+)";
    let command = words("DELETE /logs-old");
    let needs = |which: &'static [usize]| {
        move |_: &[String], named: &[bool], _: Option<&str>| {
            (!which.iter().all(|i| named[*i])).then(|| Refusal::new("not named", "named"))
        }
    };
    assert_eq!(
        refused(decide_named(&command, &rules(&[rule]), needs(&[0, 1]))).short,
        "named"
    );
    assert_eq!(decide_named(&command, &rules(&[rule]), needs(&[0])), allowed_by(rule));
    assert_eq!(decide_named(&command, &rules(&[rule]), needs(&[1])), allowed_by(rule));
    let both = "regex(DELETE /logs-old|\\S+ \\S+)";
    assert_eq!(
        decide_named(&command, &rules(&[both]), needs(&[0, 1])),
        allowed_by(both)
    );
    // The refusal of the first way is the one kept.
    let order = std::cell::RefCell::new(Vec::new());
    let count = |_: &[String], named: &[bool], _: Option<&str>| {
        order.borrow_mut().push(named.to_vec());
        Some(Refusal::new(format!("refused {}", order.borrow().len()), "no"))
    };
    assert_eq!(
        refused(decide_named(&command, &rules(&[rule]), count)).reason,
        "refused 1"
    );
    assert_eq!(order.take(), [[false, true], [true, false]]);
    // A matcher that gives the same answer again ends the ways of its rule.
    let calls = std::cell::Cell::new(0);
    let same = |args: &[String], _: &str, _: usize| {
        calls.set(calls.get() + 1);
        Some(vec![false; args.len()])
    };
    assert_eq!(
        refused(decide_named_with(&command, &rules(&["x"]), needs(&[0]), same)).short,
        "named"
    );
    assert_eq!(calls.get(), 2);
}

#[test]
fn a_matcher_of_a_kind() {
    let matches = |args: &[String], rule: &str, _: usize| (rule == "all").then(|| vec![true; args.len()]);
    let args = words("get secrets");
    assert_eq!(
        decide_named_with(&args, &rules(&["get *", "all"]), secrets_check, matches),
        allowed_by("all")
    );
    let refusal = refused(decide_named_with(&args, &rules(&["get *"]), secrets_check, matches));
    assert_eq!(refusal.short, "secrets closed");
    // Its decisions have no marks, since the base does not know its words.
    let decision = marked(|| decide_with(&args, &rules(&["x", "all"]), |_, rule| rule == "all"));
    assert_eq!(
        decision.trace().unwrap().to_json(),
        json!({"by": "allow", "at": 1, "marks": []})
    );
}

#[test]
fn an_inner_decision_that_panics_gives_the_state_back() {
    // As a panic, without its message on the screen.
    let fault = || std::panic::resume_unwind(Box::new("a fault of a check"));
    let inner_fails = || {
        let failed = std::panic::catch_unwind(|| decide_named(&words("x"), &rules(&["x"]), |_, _, _| fault()));
        assert!(failed.is_err());
    };
    let outer = decide_named_with(&slow_args(), &rules(&["inner", SLOW]), pass, |args, rule, way| {
        if rule == "inner" {
            inner_fails();
            return None;
        }
        match_named(args, rule, way)
    });
    assert_eq!(refused(outer).short, "regex rule too slow");
    // Marking ends too.
    let failed = std::panic::catch_unwind(|| marked(|| std::panic::resume_unwind(Box::new(()))));
    assert!(failed.is_err());
    assert!(decide(&words("x"), &Allow::Any).trace().is_none());
}

#[test]
fn warnings_of_a_field_of_the_target() {
    let seen = std::cell::RefCell::new(Vec::new());
    let sample = |words: &[String], rule: &str, i: usize| {
        seen.borrow_mut().push((words.join(" "), rule.to_owned(), i));
        let refused = |needs: Option<&str>| {
            Decision::Refused(Refused {
                needs: needs.map(str::to_owned),
                ..Refused::default()
            })
        };
        match words[0].as_str() {
            "delete" => refused(Some("set \"readOnly\": false on the target")),
            "drop" => refused(None),
            _ => allowed_by(rule),
        }
    };
    let list = rules(&["get *", "regex(delete .*)", "delete * ...", "drop x", "delete \\*"]);
    let warning =
        |i: usize| format!("allow[{i}]: this rule never allows anything: set \"readOnly\": false on the target");
    assert_eq!(field_warnings(&list, sample), [warning(2), warning(4)]);
    let asked: Vec<_> = seen.take().into_iter().map(|(words, _, i)| (words, i)).collect();
    let expected = [("get x", 0), ("delete x", 2), ("drop x", 3), ("delete *", 4)];
    assert_eq!(asked, expected.map(|(words, i)| (words.to_owned(), i)));
    assert!(field_warnings(&Allow::Any, sample).is_empty());
}

#[test]
fn traces() {
    let trace = |decision: Decision| decision.trace().unwrap().to_json();
    assert_eq!(
        trace(marked(|| decide(&words("x"), &Allow::Any))),
        json!({"by": "any", "at": null, "marks": []})
    );
    // A marked call inside another keeps marking on for the rest of the outer one.
    let after_inner = marked(|| {
        marked(|| ());
        decide(&words("x"), &Allow::Any)
    });
    assert!(after_inner.trace().is_some());
    let refuse_second =
        |_: &[String], _: &[bool], _: Option<&str>| Some(with_at(Refusal::new("r", "s"), vec![1], None));
    let checked = json!({"by": "check", "at": null, "marks": [{"from": 2, "to": 3, "role": "refuse"}]});
    assert_eq!(
        trace(marked(|| decide_named(&words("a b"), &Allow::Any, refuse_second))),
        checked
    );
    let checked = json!({"by": "check", "at": 1, "marks": [{"from": 2, "to": 3, "role": "refuse"}]});
    assert_eq!(
        trace(marked(|| decide_named(
            &words("a b"),
            &rules(&["x", "a *"]),
            refuse_second
        ))),
        checked
    );
    // The words that a way names, and the groups of a regex rule.
    let rule = "regex(get (\\S+)( -w)?)";
    assert_eq!(
        trace(marked(|| decide_named(&words("get pods"), &rules(&[rule]), pass))),
        json!({"by": "allow", "at": 0, "marks": [
            {"from": 0, "to": 3, "role": "match"}, {"from": 4, "to": 8, "role": "wild"}, {"from": 4, "to": 8, "role": "group", "g": 1},
        ]})
    );
    // A group that took nothing has no mark, and one that took no part neither.
    let rule = "regex(get()( x)?( )(y*)(\\S+))";
    let decision = marked(|| decide(&words("get pods"), &rules(&[rule])));
    assert_eq!(
        trace(decision)["marks"].as_array().unwrap()[2..],
        [
            json!({"from": 3, "to": 4, "role": "group", "g": 3}),
            json!({"from": 4, "to": 8, "role": "group", "g": 5})
        ]
    );
    // A reader: the place of the character it refuses, when it has one.
    let error = split_command("a \u{1f600}\u{1}").unwrap_err();
    assert_eq!(
        reader_trace(&error).to_json(),
        json!({"by": "reader", "at": null, "marks": [{"c": 4, "role": "refuse"}]})
    );
    assert_eq!(
        reader_trace(&split_command(" ").unwrap_err()).to_json()["marks"],
        json!([])
    );
}

#[test]
fn a_word_that_no_reader_gives_is_refused() {
    let refusal = plain_words_refusal(&[String::new()], &[]).unwrap();
    assert_eq!(refusal.short, "character \"\" not allowed");
    assert_eq!(plain_words_refusal(&[String::new()], &[true]), None);
    assert_eq!(plain_words_refusal(&[], &[]), None);
}

/// Two repeats in a row are slow when one character fits both: every ASCII one is tried, and two others.
#[test]
fn repeats_that_share_only_a_character_past_ascii() {
    for (rule, slow) in [
        ("regex(\\s*[\u{a0}]*)", true),
        ("regex(\\S*[é]*)", true),
        ("regex(\\s*[é]*)", false),
        ("regex(\\s*[\u{2003}]*)", false),
    ] {
        assert_eq!(rule_warning(rule).is_some(), slow, "{rule}");
    }
}
