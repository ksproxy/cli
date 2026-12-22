use super::*;
use crate::answers;
use crate::http::request::RequestOptions;
use serde_json::{Value, json};

const MODULE: &str = "kinds.engines.http";

fn split_json(split: Option<Split>) -> Value {
    split.map_or(
        Value::Null,
        |s| json!({"words": s.words, "body": s.body, "keys": s.keys, "queries": s.queries}),
    )
}

fn options(given: Option<&Value>) -> RequestOptions {
    RequestOptions {
        vhost_segment: given.is_some_and(|o| o["vhostSegment"] == true),
    }
}

#[test]
fn split_rule_and_rule_problem_answer_as_node() {
    answers::check(MODULE, "splitRule", |a| {
        let options = options(a.get(1));
        Ok(split_json(split_rule(a[0].as_str().ok_or("no rule")?, options)))
    });
    answers::check(MODULE, "ruleProblem", |a| {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let options = options(a.get(2));
        Ok(rule_problem(&text(&a[0]), &text(&a[1]), options).map_or(Value::Null, Value::from))
    });
}

fn split(rule: &str) -> Option<Split> {
    split_rule(rule, RequestOptions::default())
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn parts(words: &[&str], body: bool, keys: &[&str], queries: &[&str]) -> Option<Split> {
    Some(Split {
        words: owned(words),
        body,
        keys: owned(keys),
        queries: owned(queries),
    })
}

// test/http-engine.test.js and test/http-named.test.js
#[test]
fn a_rule_is_split_the_way_a_request_is() {
    for (rule, words, body) in [
        (
            "GET /api/dashboards/uid/*",
            &["GET", "/api", "/dashboards", "/uid", "*"][..],
            false,
        ),
        ("  GET   /_cat/...  ", &["GET", "/_cat", "..."], false),
        ("POST /*/_search +body", &["POST", "*", "/_search"], true),
        ("GET /\\*/_search", &["GET", "/*", "/_search"], false),
        ("GET /logs-*/_search", &["GET", "/logs-*", "/_search"], false),
        ("* /", &["*"], false),
        ("FETCH /x", &["FETCH", "/x"], false),
        ("OPTIONS /api", &["OPTIONS", "/api"], false),
    ] {
        assert_eq!(split(rule), parts(words, body, &[], &[]), "{rule}");
    }
    assert_eq!(
        split("POST /orders/_search +key:script_score +body +query:source +key:a"),
        parts(
            &["POST", "/orders", "/_search"],
            true,
            &["script_score", "a"],
            &["source"]
        )
    );
    let long = "q".repeat(256);
    assert_eq!(split(&format!("GET /x +query:{long}")).unwrap().queries, [long]);
    for rule in [
        "GET",
        "GET /x extra",
        "GET /x +body extra",
        "get /x",
        "CONNECT /x",
        "GET x",
        "GET //x",
        "GET /x/",
        "GET /.../x",
        "...",
        "",
        "GET /%2F",
    ] {
        assert_eq!(split(rule), None, "{rule}");
    }
    assert_eq!(
        split_rule("GET /api/%2f", RequestOptions { vhost_segment: true }),
        parts(&["GET", "/api", "/%2F"], false, &[], &[])
    );
}

#[test]
fn a_bad_rule_says_what_is_wrong_with_it() {
    let form = "FORM";
    let ending = |e: &str| {
        format!(
            "\"{e}\" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most 256 characters"
        )
    };
    for (rule, want) in [
        ("GET /x", None),
        ("ABCDEFGHIJKLMNOPQRST /x", None),
        ("ABCDEFGHIJKLMNOPQRSTU /x", Some(form.to_owned())),
        ("options /x", Some(form.into())),
        ("M-SEARCH /x", Some(form.into())),
        ("GET", Some(form.into())),
        ("GET x", Some(form.into())),
        ("GET /x +body +body", Some("+body is given twice".into())),
        ("GET /x extra", Some(ending("extra"))),
        ("GET /x +key:", Some(ending("+key:"))),
        (
            "GET /x +key:a",
            Some("a rule with +key:NAME must also end in +body, as the key is in the body".into()),
        ),
        (
            "CONNECT /x",
            Some("the method CONNECT cannot be sent: it asks for a tunnel, and ksproxy sends one request and reads its reply".into()),
        ),
    ] {
        assert_eq!(rule_problem(rule, form, RequestOptions::default()), want, "{rule}");
    }
    let long = format!("GET /x +query:{}", "q".repeat(257));
    assert!(
        rule_problem(&long, form, RequestOptions::default())
            .unwrap()
            .starts_with("\"+query:qqq")
    );
}

#[test]
fn an_ending_that_names_nothing_that_is_refused_is_an_error() {
    let endings = |keys: &[&str], queries: &[&str]| Split {
        words: Vec::new(),
        body: true,
        keys: owned(keys),
        queries: owned(queries),
    };
    let key = |name: &str| name == "script";
    let names = ["_method", "x-method-override"];
    let of = |e: &Split| ending_problem(e, &key, "script and script_score", &names);
    assert_eq!(of(&endings(&["script"], &["_METHOD"])), None);
    assert_eq!(
        of(&endings(&["script", "other"], &[])).unwrap(),
        "+key:other names nothing that is refused here: script and script_score"
    );
    assert_eq!(
        of(&endings(&[], &["_method", "page"])).unwrap(),
        "+query:page names nothing that is refused here: a rule may name the query names _method and x-method-override, in any letter case"
    );
}
