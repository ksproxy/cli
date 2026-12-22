use super::*;
use crate::allowlist::{Allow, marked};
use crate::answers::{self, is_undefined};
use crate::http::request::{Request, RequestOptions, read_request, review_words};
use crate::js;
use serde_json::{Value, json};
use std::io::Read as _;

const MODULE: &str = "kinds.engines.http";

fn strings(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter().map(|v| v.as_str().expect("a text").to_owned()).collect()
}

fn options(given: Option<&Value>) -> RequestOptions {
    RequestOptions {
        vhost_segment: given.is_some_and(|o| o["vhostSegment"] == true),
    }
}

fn named_json(named: Option<Vec<bool>>) -> Value {
    named.map_or(Value::Null, Value::from)
}

#[test]
fn the_matching_functions_answer_as_node() {
    answers::check(MODULE, "matchRequestNamed", |a| {
        let rule = a[1].as_str().ok_or("no rule")?;
        let way = a.get(3).and_then(Value::as_u64).unwrap_or(0) as usize;
        Ok(named_json(match_request_named(
            &strings(&a[0]),
            rule,
            options(a.get(2)),
            way,
        )))
    });
    answers::check(MODULE, "matchRequestRule", |a| {
        let rule = a[1].as_str().ok_or("no rule")?;
        Ok(match_request_rule(&strings(&a[0]), rule, options(a.get(2))).into())
    });
    answers::check(MODULE, "ruleEndings", |a| {
        let rule = a[0].as_str();
        Ok(match rule_endings(rule, options(a.get(1))) {
            Some(s) => json!({"words": s.words, "body": s.body, "keys": s.keys, "queries": s.queries}),
            None => json!({"keys": [], "queries": []}),
        })
    });
    answers::check(MODULE, "requestRefusal", |a| {
        let request = Request {
            method: a[0]["method"].as_str().ok_or("no method")?.to_owned(),
            segments: Vec::new(),
            query: a[0]["query"]
                .as_array()
                .ok_or("no query")?
                .iter()
                .map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned()))
                .collect(),
            body: a[0]["body"]
                .as_str()
                .map(str::to_owned)
                .filter(|_| !is_undefined(&a[0]["body"])),
        };
        let named: Vec<bool> = a[1]
            .as_array()
            .ok_or("no names")?
            .iter()
            .map(|n| n == &json!(true))
            .collect();
        let got = request_refusal(&request, &named, &strings(&a[2]["queries"]));
        Ok(got.map_or(
            Value::Null,
            |c| json!({"reason": c.refusal.reason, "short": c.refusal.short, "what": c.what}),
        ))
    });
}

/// What the http kind does with a request that the reader took: the check of `requestRefusal` with the endings of the
/// rule.
fn decide_as_the_kind(request: &Request, allow: &Allow) -> Decision {
    let check = |one: &Request, _: &[String], named: &[bool], rule: Option<&str>| {
        let queries = rule_endings(rule, RequestOptions::default())
            .map(|s| s.queries)
            .unwrap_or_default();
        request_refusal(one, named, &queries)
    };
    decide_request(request, allow, &check, RequestOptions::default())
}

fn outcome(text: &str, allow: &Allow, mark: bool) -> Value {
    match read_request(&js::parse(text).expect("JSON"), RequestOptions::default()) {
        Err(refusal) => {
            let mut out = json!({"allowed": false, "reason": refusal.reason, "short": refusal.short});
            if mark {
                out["trace"] = json!({"by": "reader", "at": null, "marks": []});
            }
            out
        }
        Ok(request) => {
            let mut out = decide_as_the_kind(&request, allow).to_json();
            out["review"] = review_words(&request).into();
            out
        }
    }
}

/// Random requests and lists with what Node says of them: tests/data/make-http-decide-cases.mjs. `KSP_HTTP_CASES` names
/// another file of cases, to compare many more.
#[test]
fn random_calls_are_decided_as_node_decides_them() {
    let file = std::env::var("KSP_HTTP_CASES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/http-decide-cases.json.gz").to_owned());
    let mut all = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut all)
        .unwrap();
    let (mut count, mut wider, mut other) = (0, Vec::new(), Vec::new());
    for line in all.lines() {
        let case = js::parse(line).unwrap();
        let text = case["text"].as_str().unwrap();
        let allow = Allow::read(&case["allow"]).unwrap();
        let mark = case["mark"] == true;
        let got = if mark {
            marked(|| outcome(text, &allow, true))
        } else {
            outcome(text, &allow, false)
        };
        let want = &case["want"];
        count += 1;
        if got != *want {
            // A call that Rust allows and Node refuses is the difference that must never be.
            let list = if got["allowed"] == true && want["allowed"] != true {
                &mut wider
            } else {
                &mut other
            };
            list.push(format!("{text} {}\n  node {want}\n  rust {got}", case["allow"]));
        }
    }
    assert!(
        wider.is_empty(),
        "{} of {count} allowed that Node refuses:\n{}",
        wider.len(),
        wider[0]
    );
    assert!(
        other.is_empty(),
        "{} of {count} differ, such as:\n{}",
        other.len(),
        other[0]
    );
    assert!(count >= 4000, "{count}");
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

fn request(value: Value) -> Request {
    read_request(&value, RequestOptions::default()).unwrap()
}

fn decide(allow: Value, value: Value) -> Decision {
    decide_as_the_kind(&request(value), &Allow::read(&allow).unwrap())
}

// test/http-engine.test.js: the rules: *, ..., \*, a literal star inside a segment, +body and regex(...)
#[test]
fn a_rule_matches_the_words_of_a_request() {
    for (rule, request, expected) in [
        ("GET /api/search", &["GET", "/api", "/search"][..], true),
        ("GET /api/search", &["GET", "/api", "/search", "/x"], false),
        ("GET /api/search", &["POST", "/api", "/search"], false),
        (
            "GET /api/dashboards/uid/*",
            &["GET", "/api", "/dashboards", "/uid", "/abc"],
            true,
        ),
        (
            "GET /api/dashboards/uid/*",
            &["GET", "/api", "/dashboards", "/uid"],
            false,
        ),
        ("GET /_cat/...", &["GET", "/_cat"], true),
        ("GET /_cat/...", &["GET", "/_cat", "/indices", "+body"], false),
        ("GET /*", &["GET", "+body"], false),
        ("GET /\\*/_search", &["GET", "/*", "/_search"], true),
        ("GET /\\*/_search", &["GET", "/logs", "/_search"], false),
        ("GET /logs-*/_search", &["GET", "/logs-2026", "/_search"], false),
        ("POST /*/_search +body", &["POST", "/logs", "/_search", "+body"], true),
        ("POST /*/_search +body", &["POST", "/logs", "/_search"], false),
        ("POST /*/_search", &["POST", "/logs", "/_search", "+body"], false),
        ("POST /... +body", &["POST", "/a", "/b", "+body"], true),
        ("* /api/health", &["DELETE", "/api", "/health"], true),
        ("regex(GET /api /v[12] /users)", &["GET", "/api", "/v1", "/users"], true),
        (
            "regex(GET /api /v[12] /users)",
            &["GET", "/api", "/v3", "/users"],
            false,
        ),
        (
            "regex(POST /logs-[a-z]+ /_search \\+body)",
            &["POST", "/logs-web", "/_search", "+body"],
            true,
        ),
        (
            "regex(POST /logs-[a-z]+ /_search)",
            &["POST", "/logs-web", "/_search", "+body"],
            false,
        ),
        ("GET /x extra", &["GET", "/x"], false),
    ] {
        assert_eq!(
            match_request_rule(&words(request), rule, RequestOptions::default()),
            expected,
            "{rule} on {request:?}"
        );
    }
    // A word rule has one way; it names its literal words and +body.
    let sent = words(&["POST", "/orders", "/_search", "+body"]);
    assert_eq!(
        match_request_named(&sent, "* /*/_search +body", RequestOptions::default(), 0),
        Some(vec![false, false, true, true])
    );
    assert_eq!(
        match_request_named(&sent, "* /*/_search +body", RequestOptions::default(), 1),
        None
    );
}

// test/http-named.test.js: the built-in refusals pass only under a rule that names what they test.
#[test]
fn a_refusal_stays_under_every_rule_that_names_nothing() {
    let wide = [
        json!(["* /..."]),
        json!(["* /... +body"]),
        json!(["regex(.*)"]),
        json!(["regex(\\S+( \\S+)*)"]),
        json!(["* /*/*"]),
        json!(["* /*/* +body"]),
        json!("any"),
    ];
    for (value, short) in [
        (json!({"method": "OPTIONS", "path": "/api"}), "method not allowed"),
        (json!({"method": "PROPFIND", "path": "/api/x"}), "method not allowed"),
        (
            json!({"method": "GET", "path": "/api/search", "body": {"q": 1}}),
            "body not allowed",
        ),
        (
            json!({"method": "HEAD", "path": "/api/search", "body": {"q": 1}}),
            "body not allowed",
        ),
        (
            json!({"method": "POST", "path": "/api/x", "query": {"_method": "DELETE"}}),
            "method override refused",
        ),
    ] {
        for allow in &wide {
            let got = decide(allow.clone(), value.clone()).to_json();
            assert_eq!(got["allowed"], false, "{value} under {allow}");
            assert_eq!(got["short"], short, "{value} under {allow}");
            assert_eq!(
                got["unmatched"],
                Value::Null,
                "never sent to a reviewer: {value} under {allow}"
            );
        }
    }
}

#[test]
fn a_rule_that_names_what_is_refused_passes_it_and_the_refusal_says_what_keeps_a_request_out() {
    let allowed = |allow: Value, value: Value| {
        let got = decide(allow.clone(), value.clone());
        assert!(got.is_allowed(), "{allow} on {value}: {got:?}");
    };
    allowed(json!(["OPTIONS /api"]), json!({"method": "options", "path": "/api"}));
    allowed(
        json!(["GET /api/search +body"]),
        json!({"method": "GET", "path": "/api/search", "body": {}}),
    );
    allowed(
        json!(["POST /api/x +query:_method"]),
        json!({"method": "POST", "path": "/api/x", "query": {"_method": "DELETE"}}),
    );
    // test/http-named.test.js: the other body form
    let under = |allow: Value, value: Value| {
        let got = decide(allow, value).to_json();
        (got["short"].clone(), got["reason"].clone(), got["unmatched"].clone())
    };
    let needed =
        "a JSON body is needed: the rule OPTIONS /x +body ends in +body, so it allows this request only with one";
    let (short, reason, _) = under(
        json!(["GET /*", "OPTIONS /x +body"]),
        json!({"method": "OPTIONS", "path": "/x"}),
    );
    assert_eq!((short, reason), (json!("body needed"), json!(needed)));
    let (short, reason, _) = under(
        json!(["PROPFIND /x"]),
        json!({"method": "PROPFIND", "path": "/x", "body": {}}),
    );
    assert_eq!(short, "body not allowed");
    assert_eq!(
        reason,
        "a body is not allowed: the rule PROPFIND /x allows this request only without one, as it does not end in +body"
    );
    // A request that no check refuses and no rule matches is still unmatched, for the reviewer.
    let (_, _, unmatched) = under(json!(["POST /x +body"]), json!({"method": "POST", "path": "/x"}));
    assert_eq!(unmatched, true);
    let got = decide(
        json!(["POST /api/*"]),
        json!({"method": "POST", "path": "/api/x", "query": {"_method": "1"}}),
    )
    .to_json();
    assert_eq!(
        got["reason"],
        "the query name _method is refused, as a server may read it as another method: the rule POST /api/* matches this request and does not name it"
    );
    let got = decide(
        json!(["regex(\\S+ /api)"]),
        json!({"method": "OPTIONS", "path": "/api"}),
    )
    .to_json();
    assert_eq!(
        got["reason"],
        "method OPTIONS is not allowed: the rule regex(\\S+ /api) matches this request, but not in a way that names it"
    );
}

#[test]
fn a_marked_decision_keeps_the_marks_of_the_check_that_refused() {
    let value = json!({"method": "OPTIONS", "path": "/api"});
    let got = marked(|| decide(json!(["* /*"]), value)).to_json();
    assert_eq!(got["trace"]["by"], "check");
    assert_eq!(got["trace"]["at"], 0);
    assert_eq!(got["trace"]["marks"][0]["role"], "refuse");
}

/// Refuses a request without a body under a rule that asks for none, after `late`.
fn late_check(late: std::time::Duration) -> impl Fn(&Request, &[String], &[bool], Option<&str>) -> Option<Checked> {
    move |one, _, _, rule| {
        std::thread::sleep(late);
        let asks = rule.is_some_and(|rule| rule.ends_with(BODY_WORD));
        (one.body.is_none() && !asks).then(|| not_named("x is refused", "x refused"))
    }
}

#[test]
fn the_other_forms_of_a_refused_request_are_tried_only_while_its_time_lasts() {
    use std::time::Duration;
    let allow = Allow::read(&json!(["POST /api", "POST /api +body"])).unwrap();
    let sent = request(json!({"method": "POST", "path": "/api"}));
    let reason = |late| match decide_request(&sent, &allow, &late_check(late), RequestOptions::default()) {
        Decision::Refused(found) => found.reason,
        other => panic!("{other:?}"),
    };
    assert!(reason(Duration::ZERO).starts_with("a JSON body is needed"));
    assert_eq!(
        reason(Duration::from_millis(450)),
        "x is refused: the rule POST /api matches this request and does not name it"
    );
}
