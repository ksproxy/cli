use super::*;
use crate::answers::{self, Thrown, is_undefined};
use serde_json::{Map, Value, json};

const MODULE: &str = "kinds.engines.http";

/// The recorded value without the keys that are `undefined`, which JavaScript reads as absent.
fn input(value: &Value) -> Value {
    match value {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(_, v)| !is_undefined(v))
                .map(|(k, v)| (k.clone(), input(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn request_json(r: &Request) -> Value {
    let mut out = Map::new();
    out.insert("method".into(), r.method.as_str().into());
    out.insert("segments".into(), r.segments.clone().into());
    out.insert(
        "query".into(),
        r.query.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>().into(),
    );
    out.insert(
        "body".into(),
        r.body.as_deref().map_or_else(|| json!({"$": "undefined"}), Value::from),
    );
    Value::Object(out)
}

fn request_of(value: &Value) -> Request {
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    Request {
        method: text(&value["method"]),
        segments: value["segments"].as_array().unwrap().iter().map(text).collect(),
        query: value["query"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (text(&p[0]), text(&p[1])))
            .collect(),
        body: value["body"].as_str().map(str::to_owned),
    }
}

fn thrown(r: Refusal) -> Thrown {
    Thrown::with_short(r.reason, r.short)
}

fn options(given: Option<&Value>) -> RequestOptions {
    RequestOptions {
        vhost_segment: given.is_some_and(|o| o["vhostSegment"] == true),
    }
}

#[test]
fn read_request_answers_as_node() {
    answers::check(MODULE, "readRequest", |a| {
        let options = options(a.get(1));
        // A BigInt cannot come from JSON, so no request that Rust reads can hold one.
        if a[0].to_string().contains(r#"{"$":"bigint""#) {
            return Err(Thrown::with_short("body cannot be written as JSON", "invalid body"));
        }
        let request = read_request(&input(&a[0]), options).map_err(thrown)?;
        Ok(request_json(&request))
    });
    answers::check(MODULE, "requestWords", |a| Ok(request_words(&request_of(&a[0])).into()));
    answers::check(MODULE, "reviewWords", |a| Ok(review_words(&request_of(&a[0])).into()));
}

fn read(input: Value) -> Result<Request, Refusal> {
    read_request(&input, RequestOptions::default())
}

fn refused(value: Value, short: &str) -> String {
    let got = read(value.clone()).expect_err(&value.to_string());
    assert_eq!(got.short, short, "{value}");
    got.reason
}

fn get(path: &str) -> Value {
    json!({"method": "GET", "path": path})
}

// test/http-engine.test.js
#[test]
fn a_good_request_gives_the_method_the_segments_the_query_and_the_body() {
    let r = read(
        json!({"method": "post", "path": "/logs-*/_search", "query": {"q": "a b", "size": 5, "pretty": true},
        "body": {"query": {"match_all": {}}}}),
    )
    .unwrap();
    assert_eq!(r.method, "POST");
    assert_eq!(r.segments, ["logs-*", "_search"]);
    assert_eq!(
        r.query,
        [
            ("q".into(), "a b".into()),
            ("size".into(), "5".into()),
            ("pretty".into(), "true".into())
        ]
    );
    assert_eq!(r.body.as_deref(), Some("{\"query\":{\"match_all\":{}}}"));
    assert_eq!(read(get("/")).unwrap().segments, Vec::<String>::new());
    assert_eq!(
        read(get("/a-b_c.d~e!$&'()*+,=:/%C3%A9%20x")).unwrap().segments,
        ["a-b_c.d~e!$&'()*+,=:", "%C3%A9%20x"]
    );
    assert_eq!(
        read(get("/%E6%97%A5/%F0%9F%98%80/a%3Fb")).unwrap().segments,
        ["%E6%97%A5", "%F0%9F%98%80", "a%3Fb"]
    );
    for method in METHODS {
        let lower = read(json!({"method": method.to_ascii_lowercase(), "path": "/x"})).unwrap();
        assert_eq!(lower.method, method);
    }
    // the kind that takes the virtual host "/"
    assert_eq!(
        read_request(&get("/api/%2F/q"), RequestOptions { vhost_segment: true })
            .unwrap()
            .segments,
        ["api", "%2F", "q"]
    );
    assert_eq!(
        request_words(&read_request(&get("/api/%2f"), RequestOptions { vhost_segment: true }).unwrap()),
        ["GET", "/api", "/%2F"]
    );
    assert_eq!(read(get("/api/%2F")).unwrap_err().short, "encoded separator");
}

#[test]
fn every_hostile_path_is_refused_with_its_short_text() {
    let long = format!("/{}", "a".repeat(2048));
    let table: &[(&str, &str)] = &[
        (&long, "path too long"),
        ("/a b", "space or control character"),
        ("/a\tb", "space or control character"),
        ("/a\nb", "space or control character"),
        ("/a\0", "space or control character"),
        ("/a\u{85}", "space or control character"),
        ("/a\u{a0}b", "space or control character"),
        ("", "path not absolute"),
        ("api/search", "path not absolute"),
        ("http://evil.example.com/x", "path not absolute"),
        ("https:/evil", "path not absolute"),
        ("/x?token=1", "query in path"),
        ("/x#frag", "query in path"),
        ("/x\\y", "backslash in path"),
        ("\\\\evil/x", "path not absolute"),
        ("/\\evil", "backslash in path"),
        ("/user@evil.example.com", "at sign in path"),
        ("//evil.example.com/x", "empty segment"),
        ("/a//b", "empty segment"),
        ("/a/", "empty segment"),
        ("/./a", "dot segment"),
        ("/a/..", "dot segment"),
        ("/a/../b", "dot segment"),
        ("/...", "dot segment"),
        ("/a%", "bad percent-encoding"),
        ("/a%2", "bad percent-encoding"),
        ("/a%zz", "bad percent-encoding"),
        ("/a%2fb", "encoded separator"),
        ("/a%2Fb", "encoded separator"),
        ("/a%5cb", "encoded separator"),
        ("/a%5Cb", "encoded separator"),
        ("/%2e%2e/x", "encoded separator"),
        ("/%2E", "encoded separator"),
        ("/a%252fb", "encoded separator"),
        ("/a%00", "encoded separator"),
        ("/a%0a", "encoded separator"),
        ("/a%7F", "encoded separator"),
        ("/a/..;/b", "semicolon in path"),
        ("/a/.;/b", "semicolon in path"),
        ("/a/..;x=1/b", "semicolon in path"),
        ("/a/;/b", "semicolon in path"),
        ("/a/b;c", "semicolon in path"),
        ("/a;", "semicolon in path"),
        ("/a/..%3B/b", "encoded separator"),
        ("/a/..%3b/b", "encoded separator"),
        ("/a/%3B", "encoded separator"),
        ("/a/%C0%AE%C0%AE", "invalid UTF-8 encoding"),
        ("/a/%C0%AF", "invalid UTF-8 encoding"),
        ("/a/%E0%80%AE", "invalid UTF-8 encoding"),
        ("/a/%C3", "invalid UTF-8 encoding"),
        ("/a/%FF", "invalid UTF-8 encoding"),
        ("/a/%ED%A0%80", "invalid UTF-8 encoding"),
        ("/a\"b", "character \"\"\" not allowed"),
        ("/<script>", "character \"<\" not allowed"),
        ("/a|b", "character \"|\" not allowed"),
        ("/{x}", "character \"{\" not allowed"),
        ("/[::1]", "character \"[\" not allowed"),
        ("/a^b", "character \"^\" not allowed"),
        ("/a`b", "character \"`\" not allowed"),
        ("/日", "character U+65E5 not allowed"),
    ];
    for (path, short) in table {
        refused(get(path), short);
    }
    refused(json!({"method": "GET", "path": 5}), "invalid path");
    refused(json!({"method": "GET"}), "invalid path");
    assert_eq!(
        refused(get("http://evil.example.com/x"), "path not absolute"),
        "path must start with \"/\": give the path only, the host comes from the target"
    );
    assert_eq!(
        refused(get("/a%2fb"), "encoded separator"),
        "path may not encode \"/\", \"\\\", \".\", \";\", \"%\" or a control character"
    );
}

#[test]
fn a_bad_request_method_query_or_body_is_refused_with_its_short_text() {
    for bad in [json!(null), json!("GET /"), json!(["GET", "/"]), json!(5)] {
        refused(bad, "invalid request");
    }
    assert_eq!(
        refused(json!({"method": "GET", "path": "/x", "headers": {}}), "unknown field"),
        "the request has an unknown field headers: a request has method, path, query and body only"
    );
    refused(json!({"path": "/x"}), "invalid method");
    refused(json!({"method": 5, "path": "/x"}), "invalid method");
    let long = "A".repeat(21);
    for method in ["M-SEARCH", "GET /x", "G\nET", "", &long] {
        let reason = refused(json!({"method": method, "path": "/x"}), "method not allowed");
        assert!(reason.ends_with("needs a rule that names it"), "{reason}");
    }
    for method in ["CONNECT", "connect"] {
        assert_eq!(
            refused(json!({"method": method, "path": "/x"}), "method not allowed"),
            "method CONNECT is not allowed: ksproxy never sends it, as it asks for a tunnel"
        );
    }
    let query = |q: Value| json!({"method": "GET", "path": "/x", "query": q});
    for bad in [json!(null), json!("a=1"), json!(["a", "1"]), json!(5)] {
        refused(query(bad), "invalid query");
    }
    let many = |n: usize| query(Value::Object((0..n).map(|i| (format!("k{i}"), json!(i))).collect()));
    assert_eq!(refused(many(51), "query too large"), "query has more than 50 names");
    assert_eq!(read(many(50)).unwrap().query.len(), 50);
    let long_name = "k".repeat(257);
    for name in ["", &long_name, "a\0b", "a\nb"] {
        let mut q = Map::new();
        q.insert(name.into(), "v".into());
        assert_eq!(
            refused(query(q.into()), "invalid query"),
            "a query name must be 1 to 256 characters without control characters"
        );
    }
    let longest = json!({"k": "v".repeat(2048)});
    assert_eq!(read(query(longest)).unwrap().query[0].1.len(), 2048);
    for value in ["v".repeat(2049), "a\rb".into(), "a\u{7f}".into()] {
        assert_eq!(
            refused(query(json!({"k": value})), "invalid query"),
            "a query value must be at most 2048 characters without control characters"
        );
    }
    for value in [json!(null), json!({}), json!([])] {
        assert_eq!(
            refused(query(json!({"k": value})), "invalid query"),
            "the query value of k must be a string, a number, true or false"
        );
    }
    let body = |b: Value| json!({"method": "POST", "path": "/x", "body": b});
    for bad in [json!(null), json!("{\"a\":1}"), json!(5), json!(true)] {
        assert_eq!(
            refused(body(bad), "invalid body"),
            "body must be a JSON object or array"
        );
    }
    let nested = |levels: usize| (0..levels).fold(json!(1), |v, _| json!([v]));
    assert_eq!(
        read(body(nested(64))).unwrap().body.unwrap(),
        format!("{}1{}", "[".repeat(64), "]".repeat(64))
    );
    assert_eq!(
        refused(body(nested(65)), "body too deep"),
        "body is nested more than 64 levels deep"
    );
    let fits = json!({"a": "x".repeat(MAX_BODY_BYTES - 8)});
    assert_eq!(read(body(fits)).unwrap().body.unwrap().len(), MAX_BODY_BYTES);
    let over = json!({"a": "x".repeat(MAX_BODY_BYTES - 7)});
    assert_eq!(refused(body(over), "body too large"), "body is larger than 64 KiB");
}
