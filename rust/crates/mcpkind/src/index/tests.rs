//! The recorded answers of src/kinds/mcp/index.js, and the cases of test/mcp-kind.test.js about its pure functions.

use super::*;
use ksp_base::answers::{self, Thrown};
use ksp_base::{Env, allowlist, js};
use serde_json::{Map, Value, json};

const MODULE: &str = "kinds.mcp.index";

fn object(value: &Value) -> Result<&Object, Thrown> {
    value.as_object().ok_or_else(|| "not an object".into())
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn pairs(value: &Value) -> Vec<(String, String)> {
    let object = value.as_object().into_iter().flatten();
    object
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

fn check(function: &str, port: impl Fn(&[Value]) -> Result<Value, Thrown>) -> usize {
    answers::check_marked(MODULE, function, |a, marking| {
        let run = || port(a).map(answers::in_node_words);
        if marking { allowlist::marked(run) } else { run() }
    })
}

#[test]
fn validate_answers_as_node() {
    check("default.validate", |a| {
        let place = a[1].as_str().ok_or("no place")?;
        // A key that is `undefined` is one that is not there.
        let mut entry = object(&a[0])?.clone();
        entry.retain(|_, value| !answers::is_undefined(value));
        Ok(validate(&entry, place).map_err(|e| Thrown::from(e.0))?.into())
    });
}

/// A call with an infinite number, as `ksproxy check` can give one: Node writes it as JSON before it decides, so null.
fn without_numbers_json_has_not(value: &Value) -> Value {
    match value {
        Value::Object(object) if object.get("$").is_some_and(|kind| kind == "number") => Value::Null,
        Value::Object(object) => {
            let object = object.iter().map(|(k, v)| (k.clone(), without_numbers_json_has_not(v)));
            Value::Object(object.collect())
        }
        Value::Array(items) => items.iter().map(without_numbers_json_has_not).collect(),
        other => other.clone(),
    }
}

#[test]
fn decide_answers_as_node() {
    check("default.decide", |a| {
        Ok(decide(object(&a[0])?, &without_numbers_json_has_not(&a[1])).to_json())
    });
}

#[test]
fn the_notes_of_a_target_answer_as_node() {
    check("default.agentSection", |a| Ok(agent_section(object(&a[0])?).into()));
    check("default.listFields", |a| Ok(list_fields(object(&a[0])?).into()));
    check("default.checkInput", |a| {
        let words = texts(&a[0]);
        // A number that no f64 holds: Node reads Infinity, Rust does not read the text (rust/DIFFERENCES.md, JSON) and
        // gives it as a text, which `decide` refuses.
        if words == ["add_comment", "{\"issue_key\":1e999}"] {
            assert_eq!(
                check_input(&words),
                json!({ "tool": "add_comment", "arguments": "{\"issue_key\":1e999}" })
            );
            let infinity = json!({ "$": "number", "v": "Infinity" });
            return Ok(json!({ "tool": "add_comment", "arguments": { "issue_key": infinity } }));
        }
        Ok(check_input(&words))
    });
    check("default.tool.auditedDetail", |a| {
        Ok(audited_detail(&without_numbers_json_has_not(&a[0])))
    });
    check("default.tool.detailText", |a| Ok(detail_text(object(&a[0])?).into()));
    check("refusedText", |a| {
        Ok(ksp_base::mcp_names::refused_text(a[0].as_str().ok_or("no name")?).into())
    });
    check("tailLines", |a| Ok(tail_lines(&texts(&a[0]), &texts(&a[1])).into()));
}

#[test]
fn what_a_local_target_needs_and_says_answers_as_node() {
    check("default.secrets", |a| {
        let needs = secrets(object(&a[0])?);
        let mut out = Map::new();
        out.insert("env".into(), needs.env.into());
        out.insert("files".into(), needs.files.into());
        if !needs.users.is_empty() {
            out.insert("users".into(), needs.users.into());
        }
        Ok(out.into())
    });
    check("default.hiddenForms", |a| {
        let values = pairs(&a[1]);
        Ok(hidden_forms(object(&a[0])?, &values).into())
    });
    check("default.valueProblem", |a| {
        Ok(value_problem(object(&a[0])?, &pairs(&a[1])).map_or(Value::Null, Into::into))
    });
}

#[test]
fn a_target_of_a_url_and_of_a_command_is_made_with_its_defaults() {
    let local = json!({ "name": "jira", "command": ["uvx", "mcp-atlassian@0.24.8"] });
    let got = validate(local.as_object().unwrap(), "mcp \"jira\"").unwrap();
    assert_eq!(
        js::stringify(&got.into()),
        r#"{"kind":"mcp","name":"jira","description":"","allow":[],"block":[],"arguments":{},"timeoutSeconds":60,"command":["uvx","mcp-atlassian@0.24.8"],"env":{}}"#
    );
}

// A `url` that is a list of one text is the text, as `new URL` reads it.
#[test]
fn a_url_is_read_as_node_reads_it() {
    let url = |value: Value| {
        let entry = json!({ "name": "a", "url": value });
        validate(entry.as_object().unwrap(), "x")
            .map(|t| t["url"].clone())
            .map_err(|e| e.0)
    };
    assert_eq!(url(json!(["HTTP://A.example"])), Ok(json!("http://a.example/")));
    assert_eq!(url(json!("http://a.example/x#")), Ok(json!("http://a.example/x#")));
    for bad in [json!(null), json!(1), json!({}), json!("a")] {
        assert_eq!(url(bad.clone()), Err("x: url: must be a URL".to_owned()), "{bad}");
    }
    assert_eq!(
        url(json!("ftp://a.example")),
        Err("x: url: must use http or https".to_owned())
    );
    let refused = Err("x: url: must not contain a user name, a password or a fragment".to_owned());
    for bad in ["http://u@a.example", "http://:p@a.example", "http://a.example#f"] {
        assert_eq!(url(json!(bad)), refused, "{bad}");
    }
}

#[test]
fn the_lines_of_a_target_answer_as_node() {
    check("default.openingMessage", |a| Ok(opening_message(object(&a[0])?).into()));
    check("default.ruleWarnings", |a| Ok(rule_warnings(object(&a[0])?).into()));
    check("default.record", |a| {
        Ok(record_of(object(&a[0]["target"])?, &texts(&a[0]["live"]["toolNames"])).into())
    });
}

// A query name is read as `URLSearchParams` reads it before it is tried.
#[test]
fn a_query_name_that_looks_like_a_secret_is_named_by_its_place() {
    let target = json!({ "allow": [], "url": "https://a.example/m?&plain=1&%74%4Fken=x&a+key=2&%zz=3&Sig" });
    let named: Vec<String> = rule_warnings(target.as_object().unwrap())
        .iter()
        .map(|w| w.split(':').next().unwrap().to_owned())
        .collect();
    assert_eq!(named, ["url.query[1]", "url.query[2]", "url.query[4]"]);
}

// The order of the variables of an environment does not reach the program, so the two are compared as maps.
#[test]
fn the_environment_of_a_server_answers_as_node() {
    let entry = json!({ "env": { "A": "1", "B": { "fromEnv": "S" }, "GONE": { "fromEnv": "NONE" } } });
    let env: Env = [("HOME", "/h"), ("GONE", "x"), ("UV_CACHE_DIR", "/c"), ("OTHER", "o")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let secrets: Env = [("S".to_owned(), "t".to_owned())].into_iter().collect();
    let made = server_env(entry.as_object().unwrap(), &env, &secrets);
    let shown: Vec<(&str, &str)> = made.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(shown, [("A", "1"), ("B", "t"), ("HOME", "/h"), ("UV_CACHE_DIR", "/c")]);
}

/// The texts a browser login never takes from a server: headerHidden of src/kinds/mcp/index.js, run with Node 24.
#[test]
fn the_secret_headers_of_a_browser_login_are_hidden_as_they_are_trimmed_echoed_and_in_json() {
    let cases = [
        r#"[["edge key\"9f/3c"],["edge key\"9f/3c","edge%20key%229f%2F3c","edge+key%229f%2F3c","edge%20key%229f%2f3c","edge+key%229f%2f3c","edge key\\\"9f/3c","edge key\\\"9f\\/3c"]]"#,
        r#"[[" padded value \n","ab<c"],[" padded value \n","ab<c","padded value","%20padded%20value%20%0A","+padded+value+%0A","%20padded%20value%20%0a","+padded+value+%0a","padded%20value","padded+value"," padded value \\n","ab\\u003cc"]]"#,
        r#"[["héllo","héllo"],["héllo"]]"#,
        // Under 8 characters and 8 bytes or more inside a JSON text.
        r#"[["é\"éé"],["é\"éé"]]"#,
        r#"[["a+b&c=d e"],["a+b&c=d e","a%2Bb%26c%3Dd%20e","a%2Bb%26c%3Dd+e","a%2bb%26c%3dd%20e","a%2bb%26c%3dd+e","a+b\\u0026c=d e"]]"#,
    ];
    for case in cases {
        let case = js::parse(case).expect("a case");
        let values: Vec<String> = case[0].as_array().unwrap().iter().map(js::to_text).collect();
        let expected: Vec<String> = case[1].as_array().unwrap().iter().map(js::to_text).collect();
        let headers: Map<String, Value> = (0..values.len())
            .map(|i| (format!("X-{i}"), format!("V{i}").into()))
            .collect();
        let target = Map::from_iter([("secretHeaders".to_owned(), headers.into())]);
        let secrets: Vec<(String, String)> = (0..values.len()).map(|i| format!("V{i}")).zip(values).collect();
        assert_eq!(header_hidden(&target, &secrets), expected);
    }
}

#[test]
fn check_with_no_word_after_the_name_gives_no_argument() {
    assert_eq!(check_input(&[]), json!({}));
}
