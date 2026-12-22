use crate::allowlist::*;
use crate::answers::{Thrown, check, check_marked, is_undefined, undefined};
use serde_json::{Map, Value, json};

const NODE: &str = "allowlist";

pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter()
        .map(|text| text.as_str().expect("a text").to_owned())
        .collect()
}

pub fn allow(value: &Value) -> Allow {
    Allow::read(value).expect("an allow list")
}

fn bools(value: &Value) -> Vec<bool> {
    let list = value.as_array().expect("a list");
    list.iter().map(|one| one == &Value::Bool(true)).collect()
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

/// The time limits are other ones here (rust/DIFFERENCES.md): the text of Node.
pub fn as_node_says(text: &str) -> String {
    text.replace("took longer than 400 ms", "took longer than 100 ms")
}

pub fn decided(decision: &Decision) -> Value {
    let mut value = decision.to_json();
    if let Some(reason) = value["reason"].as_str().map(as_node_says) {
        value["reason"] = reason.into();
    }
    value
}

/// What `port` gives, with marking on for a line that was recorded so.
pub fn as_marked<T>(is_marked: bool, port: impl FnOnce() -> T) -> T {
    if is_marked { marked(port) } else { port() }
}

fn thrown(error: AllowError) -> Thrown {
    Thrown::with_short(error.message, error.short)
}

fn marks(marks: &[Mark]) -> Value {
    marks.iter().map(Mark::to_json).collect()
}

fn refusal(value: &Value) -> Refusal {
    let field = |name: &str| value[name].as_str().map(str::to_owned);
    Refusal {
        reason: field("reason").unwrap_or_default(),
        short: field("short").unwrap_or_default(),
        needs: field("needs"),
        at: value["at"]
            .as_array()
            .map(|at| at.iter().map(|i| i.as_u64().unwrap() as usize).collect()),
        character: value["char"].as_u64().map(|at| at as usize),
    }
}

fn refusal_json(refusal: Option<Refusal>) -> Value {
    let Some(refusal) = refusal else {
        return Value::Null;
    };
    let mut object = Map::new();
    object.insert("reason".to_owned(), refusal.reason.into());
    object.insert("short".to_owned(), refusal.short.into());
    if let Some(at) = refusal.at {
        object.insert("at".to_owned(), at.into());
    }
    if let Some(at) = refusal.character {
        object.insert("char".to_owned(), at.into());
    }
    object.into()
}

#[test]
fn rules_as_text() {
    check(NODE, "isRegexRule", |a| {
        Ok(a[0].as_str().is_some_and(is_regex_rule).into())
    });
    check(NODE, "regexSource", |a| Ok(regex_source(text(&a[0])).into()));
    check(NODE, "ruleTokens", |a| Ok(rule_tokens(text(&a[0])).into()));
    check(NODE, "validateRule", |a| match a[0].as_str() {
        None => Err("rule must be a string".into()),
        Some(rule) => validate_rule(rule).map(|()| undefined()).map_err(Thrown::from),
    });
    check(NODE, "ruleSample", |a| {
        let sample = a.get(1).and_then(Value::as_str).unwrap_or("x");
        Ok(rule_sample(text(&a[0]), sample).into())
    });
    check(NODE, "countRules", |a| {
        Ok(count_rules(a[0].as_array().map(Vec::len)).into())
    });
    check(NODE, "describeAllow", |a| Ok(describe_allow(&allow(&a[0])).into()));
}

#[test]
fn slow_rules() {
    check(NODE, "ruleWarning", |a| Ok(a[0].as_str().and_then(rule_warning).into()));
    check(NODE, "allowWarnings", |a| Ok(allow_warnings(&allow(&a[0])).into()));
}

#[test]
fn matches() {
    check(NODE, "matchRule", |a| Ok(match_rule(&texts(&a[0]), text(&a[1])).into()));
    check(NODE, "matchRuleDetail", |a| {
        let Some(found) = match_rule_detail(&texts(&a[0]), text(&a[1])) else {
            return Ok(Value::Null);
        };
        let mut value = json!({"star": found.star, "rest": found.rest});
        if found.regex {
            value["regex"] = true.into();
        }
        Ok(value)
    });
    check(NODE, "matchWords", |a| {
        let found = match_words(&texts(&a[0]), &texts(&a[1]));
        Ok(found.map_or(
            Value::Null,
            |found| json!({"star": found.star, "rest": found.rest, "literal": found.literal}),
        ))
    });
}

#[test]
fn words_of_a_command() {
    check(NODE, "splitCommand", |a| {
        let words = a[0].as_str().ok_or_else(not_text).and_then(split_command);
        words.map(Value::from).map_err(thrown)
    });
    check(NODE, "tokenizeSshCommand", |a| {
        let words = a[0].as_str().ok_or_else(not_text).and_then(tokenize_ssh_command);
        words.map(Value::from).map_err(thrown)
    });
    check(NODE, "checkRawSshCommand", |a| {
        let command = a[0].as_str().ok_or_else(not_text).map_err(thrown)?;
        check_raw_ssh_command(command).map(|()| command.into()).map_err(thrown)
    });
    check_marked(NODE, "plainWordsRefusal", |a, is_marked| {
        let (words, named) = (texts(&a[0]), bools(&a[1]));
        Ok(refusal_json(as_marked(is_marked, || {
            plain_words_refusal(&words, &named)
        })))
    });
}

#[test]
fn places_of_words_in_a_pattern() {
    check(NODE, "writtenInPattern", |a| {
        Ok(written_in_pattern(text(&a[0]), text(&a[1])).into())
    });
    check(NODE, "namedInPattern", |a| {
        let unsure = a.get(2).filter(|unsure| !is_undefined(unsure)).cloned();
        let named = named_in_pattern(text(&a[0]), text(&a[1]));
        Ok(named.map_or(unsure.unwrap_or(true.into()), Value::from))
    });
}

/// A number as the answer files write it.
pub fn number(n: f64) -> Value {
    if n.is_infinite() {
        json!({"$": "number", "v": "Infinity"})
    } else {
        (n as u64).into()
    }
}

#[test]
fn ways_of_a_run() {
    check(NODE, "runWays", |a| {
        let units = |value: &Value| text(value).encode_utf16().collect::<Vec<_>>();
        let (ways, steps) = super::super::ways::counted_ways(&units(&a[0]), &units(&a[1]));
        assert_eq!(ways, run_ways(text(&a[0]), text(&a[1])));
        if let Some(work) = a.get_mut(2) {
            work["steps"] = steps.into();
        }
        Ok(number(ways))
    });
}

#[test]
fn naming() {
    check(NODE, "matchNamed", |a| {
        let way = a.get(2).and_then(Value::as_u64).unwrap_or(0) as usize;
        Ok(match_named(&texts(&a[0]), text(&a[1]), way).into())
    });
    check(NODE, "groupPlaces", |a| {
        let places = group_places(text(&a[0]), text(&a[1]));
        let places = places.map(|places| places.into_iter().map(|p| p.map(|(from, to)| vec![from, to])));
        Ok(places.map(Iterator::collect::<Vec<_>>).into())
    });
}

#[test]
fn decisions() {
    check_marked(NODE, "decide", |a, is_marked| {
        let words = texts(&a[0]);
        let Allow::Rules(rules) = allow(&a[1]) else {
            return Ok(decided(&as_marked(is_marked, || decide(&words, &Allow::Any))));
        };
        let answer = |words: &[String], rules: &[String]| {
            let allow = Allow::Rules(rules.to_vec());
            Some(decided(&as_marked(is_marked, || decide(words, &allow))))
        };
        Ok(super::as_node_gives_up(&words, &rules, answer).unwrap_or_default())
    });
}

#[test]
fn marks_of_a_decision() {
    check(NODE, "wordMarks", |a| {
        // The JavaScript takes the two roles too; every caller gives the usual ones.
        assert!(a.len() == 2, "{a:?}");
        Ok(marks(&word_marks(&texts(&a[0]), &bools(&a[1]), "match")))
    });
    check(NODE, "blockMarks", |a| {
        let named = a[3].as_array().map(|_| bools(&a[3])).unwrap_or_default();
        Ok(marks(&block_marks(&texts(&a[0]), a[2].as_str(), &named)))
    });
    check(NODE, "refusalTrace", |a| {
        let at = a[2].as_u64().map(|at| at as usize);
        Ok(refusal_trace(&texts(&a[0]), &refusal(&a[1]), at).to_json())
    });
    check_marked(NODE, "withAt", |a, is_marked| {
        if a[0].is_null() {
            return Ok(Value::Null);
        }
        let at = a[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i.as_u64().unwrap() as usize)
            .collect();
        let character = a.get(2).and_then(Value::as_u64).map(|at| at as usize);
        let given = as_marked(is_marked, || with_at(refusal(&a[0]), at, character));
        let mut value = json!({"allowed": false});
        for (key, field) in refusal_json(Some(given)).as_object().unwrap() {
            value[key] = field.clone();
        }
        Ok(value)
    });
}
