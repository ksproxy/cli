use super::*;
use crate::js;
use serde_json::{Value, json};
use std::io::Read;

fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn written(source: &Source) -> Value {
    match source {
        Source::Secret(key) => json!({"from": "secret", "key": key}),
        Source::Env(key) => json!({"from": "env", "key": key}),
        Source::File(key) => json!({"from": "file", "key": key}),
        Source::Bash(args) => json!({"from": "bash", "args": args}),
        Source::Plain(value) => json!({"from": "plain", "value": value}),
    }
}

// What src/credentials.js does with 6000 entries made at random (tests/data/make-credential-cases.mjs).
#[test]
fn entries_are_taken_restored_and_renamed_as_node_does() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/credential-cases.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    // `~` is the home folder of whoever runs the test.
    let home = js::stringify(&crate::paths::home_dir().unwrap().into());
    let all = js::parse(&text.replace("<HOME>", &home[1..home.len() - 1])).unwrap();
    let mut refs = CredentialRefs::new(vec!["WEB1_PASSWORD".to_owned()]);
    let same = |got: Value, want: &Value, what: &str, case: &Value| {
        assert_eq!(js::stringify(&got), js::stringify(want), "{what} of {case}");
    };
    for case in all["cases"].as_array().unwrap() {
        let text = |key: &str| case[key].as_str().unwrap();
        let (kind, place, about) = (text("kind"), text("where"), text("about"));
        match refs.take(kind, &object(&case["raw"]), place, about) {
            Err(error) => same(error.0.into(), &case["error"], "the error", case),
            Ok(taken) => {
                assert!(case["error"].is_null(), "no error: {case}");
                same(taken.entry.clone().into(), &case["entry"], "the entry", case);
                same(json!(taken.warnings), &case["warnings"], "the warnings", case);
                let mut checked = taken.entry.clone();
                taken.restore(&mut checked, false);
                same(checked.into(), &case["restored"], "restore", case);
                let mut route = object(taken.entry.get("tunnel").unwrap_or(&Value::Null));
                taken.restore(&mut route, true);
                same(route.into(), &case["route"], "restore of a route", case);
                for pair in case["renamed"].as_array().unwrap() {
                    let error = InventoryError(pair[0].as_str().unwrap().to_owned());
                    same(taken.rename(error).0.into(), &pair[1], "rename", case);
                }
            }
        }
    }
    let found: Vec<Value> = refs
        .refs
        .iter()
        .map(|(name, r)| {
            let fields: Vec<Value> = r.fields.iter().map(|(about, field)| json!([about, field])).collect();
            json!([name, written(&r.source), r.field, fields, r.whole])
        })
        .collect();
    same(json!(found), &all["refs"], "the references", &Value::Null);
    same(json!(refs.files), &all["files"], "the files", &Value::Null);
}

// test/credentials.test.js: credentialRefs
#[test]
fn one_reference_for_one_source() {
    let mut refs = CredentialRefs::new(Vec::new());
    let bash = |line: &str| object(&json!({"name": "x", "credentials": {"password": {"from": "bash", "args": line}}}));
    refs.take("ssh", &bash("x"), "ssh \"a\"", "a").unwrap();
    refs.take("ssh", &bash("x"), "ssh \"b\"", "b").unwrap();
    refs.take("ssh", &bash("y"), "ssh \"e\"", "e").unwrap();
    let names: Vec<&str> = refs.refs.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["bash (password)", "bash (password 2)"]);
    assert_eq!(refs.refs[0].1.fields.len(), 2);
    let plain = refs.take("sqlite", &bash("x"), "sqlite \"c\"", "c").unwrap();
    assert_eq!(plain.entry, bash("x"));
    refs.keep("ssh:a", Vec::new());
    refs.keep("ssh:b", vec!["w".into()]);
    assert_eq!(refs.warnings, [("ssh:b".to_owned(), vec!["w".to_owned()])]);
}

#[test]
fn the_text_of_a_bash_source_is_not_written() {
    let source = check_source(&json!({"from": "bash", "args": "echo hunter2"}), "e", "password").unwrap();
    assert_eq!(format!("{source:?}"), "Bash(***)");
}
