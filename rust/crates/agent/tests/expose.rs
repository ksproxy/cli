//! test/expose.test.js and the recorded answers of src/expose.js.

use ksp_agent::expose::{Entry, Only, count_text, expose_problem, exposed_of, parse_expose, unknown_kind};
use ksp_base::stand_ins::kinds;
use ksp_base::traits::Kinds;
use ksp_base::{Object, answers, own};
use serde_json::{Value, json};
use std::collections::HashMap;

mod common;

fn entry(text: &str, project: Option<&str>, kind: Option<&str>, name: Option<&str>) -> Entry {
    let own = |text: Option<&str>| text.map(str::to_owned);
    Entry {
        text: text.to_owned(),
        project: own(project),
        kind: own(kind),
        name: own(name),
    }
}

fn entries(words: &[&str]) -> Vec<Entry> {
    parse_expose(&kinds(), words).expect("entries")
}

fn written(entry: &Entry) -> Value {
    json!({"text": entry.text, "project": entry.project, "kind": entry.kind, "name": entry.name})
}

fn read(value: &Value) -> Entry {
    let text = |key: &str| value[key].as_str();
    entry(
        text("text").expect("a text"),
        text("project"),
        text("kind"),
        text("name"),
    )
}

fn object(value: Value) -> Object {
    value.as_object().expect("an object").clone()
}

#[test]
fn the_recorded_answers() {
    answers::check("expose", "parseExpose", |args| {
        let words: Vec<&str> = args[0]
            .as_array()
            .expect("words")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        Ok(match parse_expose(&kinds(), &words) {
            Ok(entries) => json!({"entries": entries.iter().map(written).collect::<Vec<_>>()}),
            Err(error) => json!({"error": error}),
        })
    });
    answers::check("expose", "exposeProblem", |args| {
        let entries: Vec<Entry> = args[0].as_array().expect("entries").iter().map(read).collect();
        let inventories: HashMap<Option<String>, Object> = args[1]["v"]
            .as_array()
            .expect("a map")
            .iter()
            .map(|pair| (pair[0].as_str().map(str::to_owned), object(pair[1].clone())))
            .collect();
        Ok(expose_problem(&kinds(), &entries, &inventories).into())
    });
    answers::check("expose", "exposedOf", |args| {
        let entries: Option<Vec<Entry>> = args[0].as_array().map(|list| list.iter().map(read).collect());
        let only = exposed_of(entries.as_deref(), args[1].as_str());
        assert!(only.is_none(), "only the answers that are no function are recorded");
        Ok(Value::Null)
    });
}

#[test]
fn a_project_a_kind_of_a_project_and_one_target_are_read() {
    assert_eq!(
        entries(&["default/local,default/ssh/dev,staging"]),
        [
            entry("default/local", None, Some("local"), None),
            entry("default/ssh/dev", None, Some("ssh"), Some("dev")),
            entry("staging", Some("staging"), None, None),
        ]
    );
    assert_eq!(
        entries(&["staging/*", "default/local/*", "default"]),
        [
            entry("staging/*", Some("staging"), None, None),
            entry("default/local/*", None, Some("local"), None),
            entry("default", None, None, None),
        ]
    );
    let flags = entries(&["default/pg/db1,a/kube,b/postgres,c/kubernetes/lab,d/sqlite,e/mcp/notes"]);
    let read: Vec<(Option<&str>, Option<&str>)> =
        flags.iter().map(|e| (e.kind.as_deref(), e.name.as_deref())).collect();
    assert_eq!(
        read,
        [
            (Some("postgres"), Some("db1")),
            (Some("kubernetes"), None),
            (Some("postgres"), None),
            (Some("kubernetes"), Some("lab")),
            (Some("sqlite"), None),
            (Some("mcp"), Some("notes")),
        ]
    );
    // An entry given twice counts once, however it is written.
    assert_eq!(
        entries(&["a,a/*", "a", "default/pg,default/postgres/*"]),
        [
            entry("a", Some("a"), None, None),
            entry("default/pg", None, Some("postgres"), None),
        ]
    );
}

#[test]
fn every_other_form_is_refused() {
    let form = "write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME";
    let why = |words: &[&str]| parse_expose(&kinds(), words).expect_err("refused");
    assert_eq!(why(&["default/s/dev"]), "default/s/dev: s is no kind of target");
    for text in [
        "*",
        "*/ssh",
        "a/*/dev",
        "a/ssh/*/x",
        "a/*/*",
        "a/ssh/de*",
        "a/ss*",
        "st*",
        "a/",
        "/ssh",
        "a//dev",
        "a/ssh/",
        "a/ssh/dev/x",
        "a/ssh/dev/*",
        "e/mcp/notes/*",
        "a/ssh/*/*",
        "e/mcp/notes/tool",
        "A",
        "a/ssh/Dev",
        "a b",
    ] {
        assert_eq!(why(&[text]), format!("{text}: {form}"), "{text}");
    }
    assert_eq!(why(&["a,"]), format!("\"\": {form}"));
    assert_eq!(why(&["a", ""]), format!("\"\": {form}"));
    assert_eq!(why(&[]), format!("nothing is named: {form}"));
}

fn inventory() -> Object {
    object(json!({
        "ssh": [{"name": "dev"}, {"name": "web1"}], "local": [{"name": "work"}], "kubernetes": [{"name": "lab"}],
        "postgres": [{"name": "db1"}], "mcp": [{"name": "notes"}],
    }))
}

#[test]
fn the_first_entry_that_matches_nothing_is_named() {
    let inventories = HashMap::from([
        (None, inventory()),
        (Some("staging".to_owned()), object(json!({"ssh": [{"name": "web1"}]}))),
        (Some("empty".to_owned()), Object::new()),
    ]);
    let problem = |word: &str| expose_problem(&kinds(), &entries(&[word]), &inventories);
    assert_eq!(
        problem("default,staging/*,default/local,default/ssh/dev,default/mcp/notes"),
        None
    );
    for (word, why) in [
        (
            "default/ssh/dve",
            "default/ssh/dve: the project default has no ssh target dve",
        ),
        ("prod", "prod: there is no project prod"),
        ("prod/ssh/dev", "prod/ssh/dev: there is no project prod"),
        (
            "staging/local",
            "staging/local: the project staging has no local target",
        ),
        ("empty", "empty: the project empty has no target"),
        (
            "staging,default/redis,prod",
            "default/redis: the project default has no redis target",
        ),
    ] {
        assert_eq!(problem(word).as_deref(), Some(why), "{word}");
    }
    assert_eq!(
        expose_problem(&kinds(), &entries(&["default"]), &HashMap::<_, Object>::new()).as_deref(),
        Some("default: there is no project default")
    );
}

fn only(words: &[&str], project: Option<&str>) -> Option<Only> {
    exposed_of(Some(&entries(words)), project)
}

#[test]
fn what_of_a_project_is_exposed() {
    assert!(only(&["staging"], None).is_none());
    assert!(only(&["default/local"], Some("staging")).is_none());
    let own = only(&["default/local,default/ssh/dev,staging"], None).expect("some");
    assert!(own("local", "work") && own("local", "other") && own("ssh", "dev"));
    assert!(!own("ssh", "web1") && !own("kubernetes", "dev"));
    let whole = only(&["default/local,staging"], Some("staging")).expect("some");
    assert!(whole("ssh", "web1"));
    for project in [None, Some("staging")] {
        assert!(exposed_of(None, project).expect("everything")("mcp", "notes"));
    }
}

#[test]
fn the_exposed_targets_are_counted_and_named() {
    let count = |words: &[&str]| count_text(&kinds(), &only(words, None).expect("some"), &inventory());
    assert_eq!(
        count(&["default/ssh/dev,default/local"]),
        "2 of 6 targets: local/work, ssh/dev"
    );
    assert_eq!(count(&["default"]), "all 6 targets");
    let everything = exposed_of(None, None).expect("everything");
    assert_eq!(
        count_text(&kinds(), &everything, &object(json!({"ssh": [{"name": "dev"}]}))),
        "all 1 target"
    );
    let nothing: Only = std::sync::Arc::new(|_, _| false);
    assert_eq!(count_text(&kinds(), &nothing, &inventory()), "0 of 6 targets");
}

// The cases of test/own-expose.test.js; `expose` with its usage is of the part commands.
fn own_project() -> HashMap<Option<String>, (Kinds, Object)> {
    let written = json!({"kinds": {"shop": {}}});
    let kinds = own::raw_kinds(&common::making_own(kinds()), &written);
    let targets = object(json!({"shop": [{"name": "shop-eu"}], "command": [{"name": "report"}]}));
    HashMap::from([(None, (kinds, targets))])
}

#[test]
fn a_word_that_could_be_the_name_of_an_own_kind_is_kept_until_the_project_is_loaded() {
    assert_eq!(
        entries(&["default/shop/shop-eu"]),
        [entry("default/shop/shop-eu", None, Some("shop"), Some("shop-eu"))]
    );
    assert_eq!(
        parse_expose(&kinds(), &["default/targets"]),
        Err("default/targets: targets is no kind of target".to_owned())
    );
}

#[test]
fn an_own_kind_and_its_targets_are_exposed_as_any_other_and_command_does_not_hold_them() {
    let project = own_project();
    let given = |word: &str| {
        let only = exposed_of(Some(&entries(&[word])), None).expect("something");
        let (own, targets) = &project[&None];
        count_text(own, &only, targets)
    };
    for word in ["default/shop", "default/shop/shop-eu"] {
        assert_eq!(expose_problem(&kinds(), &entries(&[word]), &project), None);
        assert_eq!(given(word), "1 of 2 targets: shop/shop-eu");
    }
    assert_eq!(given("default/command"), "1 of 2 targets: command/report");
    assert_eq!(given("default"), "all 2 targets");
}

#[test]
fn a_word_that_is_no_kind_of_the_project_is_named_once_the_project_is_loaded() {
    let project = own_project();
    let problem = Some("default/dns: dns is no kind of target".to_owned());
    assert_eq!(expose_problem(&kinds(), &entries(&["default/dns"]), &project), problem);
    assert_eq!(
        unknown_kind(&kinds(), &entries(&["default", "default/dns"]), &project),
        problem
    );
    let others = entries(&["default", "default/shop", "nope/dns"]);
    assert_eq!(unknown_kind(&kinds(), &others, &project), None);
    assert_eq!(
        expose_problem(&kinds(), &entries(&["default/shop/x"]), &project),
        Some("default/shop/x: the project default has no shop target x".to_owned())
    );
}
