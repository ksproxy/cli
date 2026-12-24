// test/web-fields.test.js, and the recorded answers of src/web/fields.js.
use super::*;
use crate::testing::{self, items_of};
use ksp_base::answers::{self, is_undefined};
use serde_json::{Value, json};

const MARK: &str = "SECRET-MARK";

fn rows(item: &Item) -> Vec<String> {
    fields_of(item)
        .iter()
        .map(|row| format!("{}={}", row.name, row.value))
        .collect()
}

fn rule_lines(item: &Item) -> Option<Value> {
    rules_of(item).map(|rules| json!({"allow": rules.allow, "block": rules.block}))
}

fn by_name<'a>(items: &'a [(String, Item)], kind: &str, name: &str) -> &'a Item {
    let label = format!("{kind} {name}");
    &items.iter().find(|(at, _)| *at == label).unwrap().1
}

fn first(raw: Value) -> Item {
    items_of(&raw).remove(0).1
}

fn object(value: &Value) -> Option<Object> {
    value.as_object().cloned()
}

fn item(kind: &str, target: Value, raw: Value) -> Item {
    Item {
        kind: kind.into(),
        target: object(&target),
        raw: object(&raw),
        forward: None,
    }
}

// The item with keys of its target set, or removed when the value is null.
fn changed(item: &Item, keys: Value) -> Item {
    let mut out = item.clone();
    let target = out.target.as_mut().unwrap();
    for (key, value) in keys.as_object().unwrap() {
        target.insert(key.clone(), value.clone());
    }
    out
}

fn minimal(kind: &str) -> Value {
    testing::fixtures()["MINIMAL"][kind].clone()
}

fn with(entry: &Value, more: Value) -> Value {
    let mut out = entry.clone();
    for (key, value) in more.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

fn connection() -> Vec<String> {
    let list = testing::fixtures()["CONNECTION"].as_array().unwrap().clone();
    list.iter().map(|one| one.as_str().unwrap().to_owned()).collect()
}

// The item of a recorded call. A key that is undefined is left out.
fn recorded(value: &Value) -> Item {
    let value = plain(value);
    Item {
        kind: value["base"]
            .as_str()
            .or(value["kind"].as_str())
            .unwrap_or_default()
            .into(),
        target: object(&value["target"]),
        raw: object(&value["raw"]),
        forward: value["forward"].as_str().map(str::to_owned),
    }
}

fn plain(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(plain).collect(),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(_, one)| !is_undefined(one))
                .map(|(key, one)| (key.clone(), plain(one)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn answers_as_node() {
    answers::check("web.fields", "fieldsOf", |a| {
        let rows = fields_of(&recorded(&a[0]));
        Ok(rows
            .iter()
            .map(|row| json!({"name": row.name, "value": row.value}))
            .collect())
    });
    answers::check("web.fields", "rulesOf", |a| {
        Ok(rule_lines(&recorded(&a[0])).unwrap_or(Value::Null))
    });
    answers::check("web.fields", "jsonOf", |a| {
        let item = recorded(&a[0]);
        let written = a.get(1).filter(|written| !is_undefined(written)).map(plain);
        Ok(json_of(&item, written.as_ref()))
    });
}

const FULL_ROWS: [(&str, &[&str]); 27] = [
    ("ssh web1", &["description=web box", "maxOutputKiB=2048"]),
    ("kubernetes kube1", &["description=lab cluster"]),
    ("local infra", &["description=infra folder"]),
    (
        "http api",
        &["tls=https", "auth.headerEnv=API_KEY", "description=status api"],
    ),
    (
        "command report",
        &[
            "env.CHILD_TOKEN=REPORT_TOKEN",
            "description=reports",
            "ping=status --quick",
            "pingEvery=60",
        ],
    ),
    (
        "elasticsearch es1",
        &["tls=https", "auth.apiKeyEnv=ES_KEY", "description=search"],
    ),
    (
        "elasticsearch es2",
        &[
            "tls=https",
            "auth.basicUserEnv=ES_USER",
            "auth.basicPasswordEnv=ES_PASS",
        ],
    ),
    (
        "rabbitmq mq1",
        &[
            "tls=http",
            "auth.basicUserEnv=MQ_USER",
            "auth.basicPasswordEnv=MQ_PASS",
            "description=queues",
        ],
    ),
    (
        "redis cache",
        &["tls=true", "userEnv=R_USER", "passwordEnv=R_PASS", "description=cache"],
    ),
    (
        "redis cache2",
        &["userEnv=R_USER", "passwordEnv=R_PASS", "uriEnv=R_URI"],
    ),
    (
        "postgres pg",
        &["passwordEnv=PG_PASS", "readOnly=false", "description=shop db"],
    ),
    ("postgres pg2", &["uriEnv=PG_URI"]),
    ("postgres pg3", &["passwordEnv=PG_PASS", "userEnv=PG_USER"]),
    ("postgres pg4", &["passwordEnv=PG_PASS", "portforward=shop-way"]),
    (
        "mysql my",
        &[
            "passwordEnv=MY_PASS",
            "readOnly=false",
            "tls=require",
            "description=billing db",
        ],
    ),
    (
        "mysql my2",
        &["passwordEnv=MY_PASS", "tls=require", "userEnv=MY_USER", "uriEnv=MY_URI"],
    ),
    ("sqlite lite", &["readOnly=false", "description=app db"]),
    (
        "oracle ora",
        &[
            "passwordEnv=ORA_PASS",
            "readOnly=false",
            "description=erp database",
            "userEnv=ORA_USER",
        ],
    ),
    (
        "mongodb mongo",
        &["uriEnv=MONGO_URI", "writes=true", "description=docs"],
    ),
    ("kafka events", &["writes=true", "description=events"]),
    (
        "cassandra cass",
        &[
            "passwordEnv=CASS_PASS",
            "readOnly=false",
            "tls=require",
            "description=events db",
        ],
    ),
    ("cassandra cass2", &["passwordEnv=CASS_PASS", "userEnv=CASS_USER"]),
    (
        "mcp jira",
        &[
            "description=tickets",
            "timeoutSeconds=30",
            "env.JIRA_URL=set",
            "env.JIRA_TOKEN=JIRA_TOKEN",
        ],
    ),
    (
        "mcp remote",
        &[
            "tls=https",
            "tokenEnv=MCP_TOKEN",
            "userEnv=MCP_USER",
            "pingTimeoutSeconds=25",
        ],
    ),
    ("mcp oauth1", &["tls=http"]),
    (
        "mssql ms",
        &[
            "passwordEnv=MS_PASS",
            "readOnly=false",
            "tls=require",
            "description=order db",
        ],
    ),
    ("mssql ms2", &["passwordEnv=MS_PASS", "userEnv=MS_USER"]),
];

#[test]
fn the_fields_of_a_target_of_each_kind() {
    let items = items_of(&testing::fixtures()["FULL"]);
    let wanted: Vec<_> = FULL_ROWS.iter().collect();
    let labels: Vec<&str> = items.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, wanted.iter().map(|(label, _)| *label).collect::<Vec<_>>());
    for ((label, item), (_, want)) in items.iter().zip(wanted) {
        let shown = rows(item);
        assert_eq!(&shown, want, "{label}");
        for value in connection().iter().map(String::as_str).chain([MARK]) {
            assert!(!shown.join("\n").contains(value), "{label}: {value}");
        }
    }
}

#[test]
fn the_list_of_fields() {
    let names = |list: &[(&'static str, Format)]| list.iter().map(|(name, _)| *name).collect::<Vec<_>>();
    assert_eq!(names(EVERY), ["description", "maxOutputKiB", "portforward"]);
    let sql = "uriEnv userEnv passwordEnv readOnly tls";
    let wanted = [
        ("ssh", ""),
        ("kubernetes", ""),
        ("local", ""),
        ("http", "baseUrl auth"),
        ("command", "env ping pingEvery"),
        ("elasticsearch", "baseUrl url auth"),
        ("rabbitmq", "baseUrl url auth"),
        ("redis", "tls uriEnv userEnv passwordEnv"),
        ("postgres", sql),
        ("mysql", sql),
        ("sqlite", "readOnly"),
        ("oracle", "userEnv passwordEnv readOnly tls"),
        ("mongodb", "uriEnv writes"),
        ("kafka", "writes"),
        ("cassandra", "userEnv passwordEnv readOnly tls"),
        ("mcp", "url env tokenEnv userEnv timeoutSeconds pingTimeoutSeconds"),
        ("mssql", "userEnv passwordEnv readOnly tls"),
    ];
    for (kind, list) in wanted {
        assert_eq!(names(kind_formats(kind)).join(" "), list, "{kind}");
    }
    // Every kind of this version has its list, and no other kind has one.
    let keys: Vec<&str> = ksp_kinds::all().iter().map(|kind| kind.names().key).collect();
    assert_eq!(keys, wanted.map(|(kind, _)| kind));
    assert!(kind_formats("constructor").is_empty());
}

#[test]
fn every_field_name_is_a_key_of_the_targets_of_its_kind() {
    let full = testing::fixtures()["FULL"].clone();
    let items = items_of(&full);
    for kind in ksp_kinds::all().iter() {
        let key = kind.names().key;
        let mut keys: Vec<&String> = items
            .iter()
            .filter(|(_, i)| i.kind == key)
            .flat_map(|(_, i)| i.target.as_ref().unwrap().keys())
            .collect();
        for entry in full[key].as_array().unwrap() {
            keys.extend(entry.as_object().unwrap().keys());
        }
        for (name, _) in kind_formats(key) {
            assert!(keys.iter().any(|known| *known == name), "{key}: {name}");
        }
    }
    for (name, _) in EVERY {
        let in_target = items
            .iter()
            .any(|(_, i)| i.target.as_ref().unwrap().contains_key(*name));
        let in_file = full
            .as_object()
            .unwrap()
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .any(|entry| entry.get(*name).is_some());
        assert!(in_target || in_file, "{name}");
    }
}

#[test]
fn every_default_is_left_out() {
    let expected = json!({
        "ssh": [[]], "kubernetes": [[]], "local": [[]], "http": [["tls=https"]], "command": [[]],
        "elasticsearch": [["tls=https"]], "rabbitmq": [["tls=http"]], "redis": [[]],
        "postgres": [["passwordEnv=PG_PASS"]], "mysql": [["passwordEnv=MY_PASS"]], "sqlite": [[]],
        "oracle": [["passwordEnv=ORA_PASS"]], "mongodb": [["uriEnv=MONGO_URI"]], "kafka": [[]],
        "cassandra": [["passwordEnv=CASS_PASS"]], "mcp": [[], ["tls=https"]], "mssql": [["passwordEnv=MS_PASS"]],
    });
    let given = json!({"description": "", "maxOutputKiB": 256, "fileRoots": [], "block": []});
    let defaults = json!({
        "kubernetes": {"manifestRoots": []},
        "redis": {"port": 6379, "tls": false, "db": 0},
        "postgres": {"port": 5432, "readOnly": true, "tls": "prefer"},
        "mysql": {"port": 3306, "readOnly": true, "tls": "prefer", "client": "mysql"},
        "sqlite": {"readOnly": true},
        "oracle": {"port": 1521, "readOnly": true},
        "cassandra": {"port": 9042, "readOnly": true},
        "mssql": {"port": 1433, "readOnly": true},
        "mongodb": {"writes": false, "joins": false},
        "kafka": {"writes": false},
        "command": {"args": [], "env": {}},
    });
    let shown = |raw: &Value| items_of(raw).iter().map(|(_, item)| rows(item)).collect::<Vec<_>>();
    for kind in ksp_kinds::all().iter() {
        let key = kind.names().key;
        assert_eq!(json!(shown(&json!({key: minimal(key)}))), expected[key], "{key}");
        let spelled: Vec<Value> = minimal(key)
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let entry = with(entry, given.clone());
                defaults
                    .get(key)
                    .map_or(entry.clone(), |more| with(&entry, more.clone()))
            })
            .collect();
        assert_eq!(
            json!(shown(&json!({key: spelled}))),
            expected[key],
            "{key} with its defaults spelled out"
        );
    }
    let remote = with(
        &minimal("mcp")[1],
        json!({"timeoutSeconds": 60, "login": "none", "arguments": {}}),
    );
    assert_eq!(shown(&json!({"mcp": [remote]})), [vec!["tls=https".to_string()]]);
    let reviewed = first(json!({
        "reviewers": {"rev1": {"baseUrl": "https://web1.example.com/v1", "model": "model1"}},
        "ssh": [with(&minimal("ssh")[0], json!({"allow": ["uptime"], "review": {"reviewer": "rev1", "policy": "only reads", "accept": ["sure"]}}))],
    }));
    assert!(rows(&reviewed).is_empty());
    for (kind, written) in [
        ("redis", "tls=false"),
        ("postgres", "tls=prefer"),
        ("mysql", "tls=prefer"),
    ] {
        let entry = json!({"name": "one", "uriEnv": "SHOP_URI"});
        let mut spelled = with(&with(&entry, json!({"name": "two"})), given.clone());
        spelled = with(&spelled, defaults[kind].clone());
        spelled.as_object_mut().unwrap().shift_remove("port");
        assert_eq!(
            json!(shown(&json!({kind: [entry, spelled]}))),
            json!([["uriEnv=SHOP_URI"], [written, "uriEnv=SHOP_URI"]]),
            "{kind}"
        );
    }
    let named = json!({"redis": [{"name": "one", "uriEnv": "SHOP_URI", "tls": true}], "postgres": [{"name": "two", "uriEnv": "SHOP_URI", "tls": "verify"}]});
    assert_eq!(
        json!(shown(&named)),
        json!([["tls=true", "uriEnv=SHOP_URI"], ["tls=verify", "uriEnv=SHOP_URI"]])
    );
    // cassandra: a plain connection, or verify with a caFile, is the default; oracle: the same two defaults.
    let with_ca = |kind: &str, more: Value| rows(&first(json!({kind: [with(&minimal(kind)[0], more)]})));
    assert_eq!(
        with_ca("cassandra", json!({"caFile": "/etc/ssl/events-ca.pem"})),
        ["passwordEnv=CASS_PASS"]
    );
    assert_eq!(
        with_ca("cassandra", json!({"tls": "require"})),
        ["passwordEnv=CASS_PASS", "tls=require"]
    );
    assert_eq!(
        with_ca("oracle", json!({"caFile": "/etc/ssl/erp-ca.pem"})),
        ["passwordEnv=ORA_PASS"]
    );
    let verify = first(json!({"postgres": [with(&minimal("postgres")[0], json!({"tls": "verify"}))]}));
    assert_eq!(rows(&verify).last().unwrap(), "tls=verify");
}

#[test]
fn a_later_field_is_not_shown_and_a_value_of_another_type_shows_as_set() {
    let ssh = first(json!({"ssh": minimal("ssh")}));
    let later = changed(
        &ssh,
        json!({"laterField": format!("{MARK}-30"), "host": {"nested": format!("{MARK}-31")}, "jumps": 3,
        "description": 7, "maxOutputKiB": [format!("{MARK}-32")]}),
    );
    assert_eq!(rows(&later), ["description=7", "maxOutputKiB=set"]);
    let mcp = first(json!({"mcp": [minimal("mcp")[0]]}));
    let odd = changed(&mcp, json!({"command": "one word", "env": {"A": 5}}));
    assert_eq!(rows(&odd), ["env.A=set"]);
    let http = first(json!({"http": minimal("http")}));
    let bad = changed(
        &http,
        json!({"baseUrl": format!("not a url {MARK}-33"), "auth": "bearer"}),
    );
    assert_eq!(rows(&bad), ["tls=set", "auth=set"]);
    for url in [
        json!(format!("ftp://web1.example.com/{MARK}-34")),
        json!(5),
        json!({"toString": 1}),
    ] {
        assert_eq!(rows(&changed(&http, json!({"baseUrl": url}))), ["tls=set"], "{url}");
    }
    let unknown = item(
        "later",
        json!({"name": "x1", "where": format!("{MARK}-35"), "description": "later box", "allow": []}),
        Value::Null,
    );
    assert_eq!(rows(&unknown), ["description=later box"]);
}

#[test]
fn an_entry_of_a_file_that_is_not_valid_shows_each_field_of_the_list_as_set() {
    let entry = |kind: &str, raw: Value| item(kind, Value::Null, raw);
    let ssh = entry(
        "ssh",
        json!({"name": "web1", "host": format!("{MARK}-40"), "allow": ["uptime"], "odd": 1}),
    );
    assert!(rows(&ssh).is_empty());
    let of = |kind: &str, raw: Value| rows(&entry(kind, raw));
    assert_eq!(
        of("ssh", json!({"description": "d", "host": "x", "maxOutputKiB": 5})),
        ["description=set", "maxOutputKiB=set"]
    );
    assert_eq!(
        of("ssh", json!({"portforward": {"to": "t"}, "tunnel": {}})),
        ["portforward=set"]
    );
    assert_eq!(
        of("postgres", json!({"host": "h", "passwordEnv": "p", "readOnly": 1})),
        ["passwordEnv=set", "readOnly=set"]
    );
    assert_eq!(
        of(
            "postgres",
            json!({"uriEnv": "postgres://x", "userEnv": "u", "port": 5432})
        ),
        ["uriEnv=set", "userEnv=set"]
    );
    assert!(of("later", json!({"passwordEnv": "p"})).is_empty());
    assert_eq!(
        of("http", json!({"baseUrl": "https://x", "description": "api"})),
        ["tls=set", "description=set"]
    );
    assert_eq!(of("mcp", json!({"url": "http://x"})), ["tls=set"]);
    for kind in ["elasticsearch", "rabbitmq"] {
        for url in ["https://192.0.2.20:9200/a", "http://192.0.2.21:15672/a"] {
            assert_eq!(
                of(kind, json!({"url": url, "description": "search"})),
                ["tls=set", "description=set"],
                "{kind} {url}"
            );
        }
    }
    assert_eq!(rule_lines(&ssh), None);
}

#[test]
fn the_rules_of_a_target_whole() {
    let items = items_of(&testing::fixtures()["FULL"]);
    assert_eq!(
        rule_lines(by_name(&items, "ssh", "web1")),
        Some(json!({"allow": ["uptime", "df -h"], "block": ["rm *"]}))
    );
    assert_eq!(
        rule_lines(by_name(&items, "mcp", "jira")),
        Some(
            json!({"allow": ["jira_get_issue", "jira_add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}"], "block": ["jira_delete"]})
        )
    );
    let any = first(json!({"ssh": [with(&minimal("ssh")[0], json!({"allow": "any"}))]}));
    assert_eq!(rule_lines(&any), Some(json!({"allow": ["any"], "block": []})));
    // A target without a list, which no validated target is.
    assert_eq!(
        rule_lines(&item("ssh", json!({}), Value::Null)),
        Some(json!({"allow": [], "block": []}))
    );
}

// ------------------------------------------------------------------------------------------------ the JSON view

fn written(kind: &str, name: &str) -> Value {
    let list = testing::fixtures()["FULL"][kind].as_array().unwrap().clone();
    list.into_iter().find(|entry| entry["name"] == name).unwrap()
}

// The marks of what is never shown, in every field that is hidden, also those that this version does not know.
fn marked() -> Value {
    let m = |n: u32| format!("{MARK}-{n}");
    json!({
        "host": m(60), "port": m(61), "user": m(62), "database": m(63), "url": m(64), "baseUrl": m(65),
        "tunnel": {"host": m(66), "jumps": [m(67)]}, "jumps": [m(68)], "options": [m(69)], "headers": {"Authorization": m(70)},
        "init": [m(71)], "identityFile": m(72), "folder": m(73), "program": m(74), "kubeconfig": m(75), "file": m(76),
        "nested": {"deeper": {"deepest": {"more": {"host": m(77)}}}}, "list": [m(78), {"host": m(79)}],
        "futureField": {"host": m(80), "port": 5432, "ports": [1, 2]},
    })
}

// Whether every value of a tree is [hidden]: its keys do not count.
fn all_hidden(tree: &Value) -> bool {
    match tree {
        Value::Object(object) => object.values().all(all_hidden),
        Value::Array(items) => items.iter().all(all_hidden),
        other => other == HIDDEN,
    }
}

#[test]
fn json_of_shows_a_key_only_by_the_list_and_every_other_value_is_hidden() {
    for (label, item) in items_of(&testing::fixtures()["FULL"]) {
        let (kind, name) = label.split_once(' ').unwrap();
        let entry = with(&written(kind, name), marked());
        let tree = json_of(&item, Some(&entry));
        let mut keys = vec!["name"];
        keys.extend(
            entry
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .filter(|key| *key != "name"),
        );
        assert_eq!(tree.as_object().unwrap().keys().collect::<Vec<_>>(), keys, "{label}");
        let text = js::stringify(&tree);
        for value in connection().iter().map(String::as_str).chain([MARK]) {
            assert!(!text.contains(value), "{label}: {value}");
        }
        for key in marked().as_object().unwrap().keys() {
            if written(kind, name).get(key).is_none() {
                assert!(all_hidden(&tree[key]), "{label}: {key} {}", tree[key]);
            }
        }
        if let Some(tunnel) = tree.get("tunnel") {
            assert_eq!(*tunnel, json!({"host": HIDDEN, "jumps": HIDDEN}));
        }
        assert_eq!(
            tree["futureField"],
            json!({"host": HIDDEN, "port": HIDDEN, "ports": HIDDEN})
        );
        assert_eq!(tree["nested"], json!({"deeper": {"deepest": {"more": HIDDEN}}}));
        assert_eq!(tree["list"], HIDDEN);
        assert_eq!(tree["name"], name);
    }
}

#[test]
fn json_of_shows_the_fields_of_the_table_as_written() {
    let items = items_of(&testing::fixtures()["FULL"]);
    let tree = |kind: &str, name: &str| json_of(by_name(&items, kind, name), Some(&written(kind, name)));
    let h = HIDDEN;
    assert_eq!(
        js::stringify(&tree("ssh", "web1")),
        js::stringify(
            &json!({"name": "web1", "host": h, "identityFile": h, "options": h, "jumps": h, "init": h,
            "description": "web box", "allow": ["uptime", "df -h"], "block": ["rm *"],
            "review": {"reviewer": h, "policy": h, "accept": h}, "maxOutputKiB": 2048, "fileRoots": h})
        )
    );
    let http = tree("http", "api");
    assert_eq!(http["auth"], json!({"headerName": h, "headerEnv": "API_KEY"}));
    assert_eq!(http["baseUrl"], h);
    assert_eq!(http["allow"], json!(["GET /status"]));
    assert_eq!(
        tree("command", "report")["env"],
        json!({"CHILD_TOKEN": {"fromEnv": "REPORT_TOKEN"}})
    );
    let command = first(json!({"command": [minimal("command")[0]]}));
    let env = json!({"LANG": "C", "N": 5, "F": {"fromEnv": "F_VAR"}});
    assert_eq!(
        json_of(&command, Some(&json!({"name": "report", "env": env})))["env"],
        env
    );
    assert_eq!(tree("elasticsearch", "es1")["apiKeyEnv"], "ES_KEY");
    assert_eq!(tree("elasticsearch", "es2")["userEnv"], "ES_USER");
    assert_eq!(tree("elasticsearch", "es2")["passwordEnv"], "ES_PASS");
    assert_eq!(tree("rabbitmq", "mq1")["userEnv"], "MQ_USER");
    assert_eq!(tree("rabbitmq", "mq1")["passwordEnv"], "MQ_PASS");
    assert_eq!(tree("elasticsearch", "es1")["url"], h);
    let redis = tree("redis", "cache");
    let shown: Vec<&Value> = ["host", "port", "tls", "db", "userEnv", "passwordEnv"]
        .iter()
        .map(|key| &redis[*key])
        .collect();
    assert_eq!(json!(shown), json!([h, h, true, h, "R_USER", "R_PASS"]));
    assert_eq!(tree("postgres", "pg4")["portforward"], "shop-way");
    let pg = tree("postgres", "pg");
    let shown: Vec<(&String, &Value)> = pg
        .as_object()
        .unwrap()
        .iter()
        .filter(|(key, value)| **value != h && *key != "review")
        .collect();
    assert_eq!(
        json!(shown),
        json!([
            ["name", "pg"],
            ["passwordEnv", "PG_PASS"],
            ["readOnly", false],
            ["tls", "verify"],
            ["description", "shop db"],
            ["allow", ["select *"]],
            ["block", ["select * from secrets"]]
        ])
    );
    assert_eq!(tree("mongodb", "mongo")["writes"], true);
    let jira = tree("mcp", "jira");
    assert_eq!(
        jira["env"],
        json!({"JIRA_URL": h, "JIRA_TOKEN": {"fromEnv": "JIRA_TOKEN"}})
    );
    assert_eq!(
        json!([jira["timeoutSeconds"], jira["command"], jira["arguments"]]),
        json!([30, h, {"x": h}])
    );
    assert_eq!(jira["allow"].as_array().unwrap().len(), 2);
    assert_eq!(jira["allow"][0], "jira_get_issue");
    assert!(jira["allow"][1].as_str().unwrap().contains("jira_add_comment"));
    let remote = tree("mcp", "remote");
    assert_eq!(
        json!([remote["tokenEnv"], remote["userEnv"], remote["url"]]),
        json!(["MCP_TOKEN", "MCP_USER", h])
    );
    assert_eq!(remote["pingTimeoutSeconds"], 25);
}

#[test]
fn json_of_hides_a_value_of_the_wrong_type_and_a_later_field() {
    let h = HIDDEN;
    let ssh = first(json!({"ssh": [with(&minimal("ssh")[0], json!({"allow": "any"}))]}));
    let entry = json!({"name": "web1", "host": "x", "allow": "any", "laterField": "x"});
    assert_eq!(
        json_of(&ssh, Some(&entry)),
        json!({"name": "web1", "host": h, "allow": "any", "laterField": h})
    );
    let mcp = first(json!({"mcp": [minimal("mcp")[0]]}));
    let odd = json!({"name": "jira", "description": {"x": "x"}, "maxOutputKiB": [1], "timeoutSeconds": null, "env": "text", "tokenEnv": {"y": "y"}, "command": ["a"]});
    assert_eq!(
        json_of(&mcp, Some(&odd)),
        json!({"name": "jira", "description": h, "maxOutputKiB": h, "timeoutSeconds": h, "env": h, "tokenEnv": h, "command": h})
    );
    let env = json!({"name": "jira", "env": {"A": 5, "B": {"fromEnv": ["x"]}, "C": {"fromEnv": "NAME", "plain": "p"}}});
    assert_eq!(
        json_of(&mcp, Some(&env))["env"],
        json!({"A": h, "B": h, "C": {"fromEnv": "NAME", "plain": h}})
    );
    assert_eq!(json_of(&ssh, Some(&json!({"name": 5})))["name"], h);
    let mut deep = json!(format!("{MARK}-96"));
    for _ in 0..20 {
        deep = json!({"a": deep});
    }
    let cut = js::stringify(&json_of(&ssh, Some(&json!({"name": "web1", "deep": deep}))));
    assert!(!cut.contains(MARK));
    assert!(cut.len() < 200);
    let many = |value: Value| (0..5000).map(|i| (format!("k{i}"), value.clone())).collect::<Object>();
    let mut wide = Object::new();
    wide.insert("name".into(), "web1".into());
    wide.extend(many(json!(1)));
    assert_eq!(
        json_of(&ssh, Some(&Value::Object(wide))).as_object().unwrap().len(),
        500
    );
    let inner = json_of(&ssh, Some(&json!({"name": "web1", "obj": many(json!({"a": 1}))})));
    assert!(js::stringify(&inner).len() < 20000);
    let proto = json_of(
        &ssh,
        Some(&js::parse(r#"{"name":"web1","__proto__":{"host":"x"}}"#).unwrap()),
    );
    assert_eq!(
        proto.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["name", "__proto__"]
    );
}

#[test]
fn json_of_an_entry_that_is_not_valid_shows_its_name_only() {
    let h = HIDDEN;
    let raw = json!({"host": "x", "name": "pg", "passwordEnv": "x", "description": "x", "allow": ["x"], "tunnel": {"host": "x"}});
    let pg = item("postgres", Value::Null, raw);
    assert_eq!(
        js::stringify(&json_of(&pg, None)),
        js::stringify(
            &json!({"name": "pg", "host": h, "passwordEnv": h, "description": h, "allow": h, "tunnel": {"host": h}})
        )
    );
    assert!(
        json_of(&item("postgres", Value::Null, json!({"host": "x"})), None)
            .get("name")
            .is_none()
    );
}

#[test]
fn json_of_without_the_entry_follows_the_validated_target() {
    let pg = first(
        json!({"postgres": [with(&minimal("postgres")[0], json!({"description": "shop", "allow": ["select *"]}))]}),
    );
    let tree = json_of(&pg, None);
    assert_eq!(tree["name"], "pg");
    assert_eq!(tree["passwordEnv"], "PG_PASS");
    assert_eq!(tree["host"], HIDDEN);
    assert_eq!(tree["allow"], json!(["select *"]));
    assert!(!js::stringify(&tree).contains("192.0.2"));
    let any = first(json!({"ssh": [with(&minimal("ssh")[0], json!({"allow": "any"}))]}));
    assert_eq!(json_of(&any, None)["allow"], "any");
    assert_eq!(json_of(&item("ssh", Value::Null, Value::Null), None), Value::Null);
    let unknown = item(
        "later",
        json!({"name": "x1", "where": "x", "description": "later box", "allow": [], "block": []}),
        Value::Null,
    );
    assert_eq!(
        json_of(&unknown, None),
        json!({"name": "x1", "where": HIDDEN, "description": "later box", "allow": [], "block": []})
    );
}

// What a source of a credential shows: from, and the name of a secret or a variable.
#[test]
fn json_of_shows_of_a_source_only_where_its_value_comes_from() {
    let item = first(json!({"ssh": minimal("ssh")}));
    let h = HIDDEN;
    let credentials = json!({
        "a": {"from": "secret", "key": "NAME_A"}, "b": {"from": "env", "key": "lower"}, "c": {"from": "bash", "args": "x", "key": "C"},
        "d": {"from": "file", "key": "/x"}, "e": {"from": "secret", "key": ["E_NAME"]}, "f": {"from": "secret"},
        "g": {"from": "secret", "key": {"toString": 1}}, "headers": {"x": "y"}, "deep": {"a": {"b": {"c": 1}}},
    });
    let tree = json_of(&item, Some(&json!({"name": "web1", "credentials": credentials})));
    assert_eq!(
        tree["credentials"],
        json!({"a": {"from": "secret", "key": "NAME_A"}, "b": {"from": "env", "key": h}, "c": {"from": "bash", "args": h, "key": h},
               "d": {"from": "file", "key": h}, "e": {"from": "secret", "key": ["E_NAME"]}, "f": {"from": "secret"},
               "g": {"from": "secret", "key": h}, "headers": {"x": h}, "deep": {"a": {"b": h}}})
    );
}

// A target that has a key portforward of its own shows the entry that the item has, which may be none.
#[test]
fn a_portforward_of_a_target_without_one_and_a_written_entry_that_is_no_object() {
    let item = item(
        "ssh",
        json!({"name": "web1", "portforward": "left-over", "allow": []}),
        Value::Null,
    );
    assert!(rows(&item).is_empty());
    assert_eq!(json_of(&item, Some(&Value::Null))["name"], "web1");
}

// /^[A-Z_][A-Z0-9_]{0,63}$/ of a source's key.
#[test]
fn a_key_of_a_source_shows_only_when_it_is_the_name_of_a_variable() {
    let item = first(json!({"ssh": minimal("ssh")}));
    let long = "A".repeat(64);
    let cases = [
        ("", false),
        ("1A", false),
        ("Aa", false),
        ("A-b", false),
        ("_1", true),
        (long.as_str(), true),
        (&"A".repeat(65), false),
    ];
    for (key, shows) in cases {
        let credentials = json!({"a": {"from": "secret", "key": key}});
        let tree = json_of(&item, Some(&json!({"name": "web1", "credentials": credentials})));
        let expected = if shows { key } else { HIDDEN };
        assert_eq!(tree["credentials"]["a"]["key"], expected, "{key:?}");
    }
}

#[test]
fn a_hidden_value_beside_from_env_or_in_auth_is_cut_at_the_same_depth() {
    let command = item("command", json!({"name": "report", "allow": []}), Value::Null);
    let env = json!({"A": {"fromEnv": "X", "more": {"a": {"b": "s"}}}});
    let tree = json_of(&command, Some(&json!({"name": "report", "env": env})));
    assert_eq!(tree["env"]["A"], json!({"fromEnv": "X", "more": {"a": HIDDEN}}));
    let mcp = item("mcp", json!({"name": "jira", "allow": []}), Value::Null);
    let auth = json!({"token": {"a": {"b": {"c": "s"}}}});
    let tree = json_of(&mcp, Some(&json!({"name": "jira", "auth": auth})));
    assert_eq!(tree["auth"]["token"], json!({"a": {"b": HIDDEN}}));
}

#[test]
fn a_variable_that_is_an_empty_object_has_no_row() {
    let command = item(
        "command",
        json!({"name": "report", "env": {"A": {}, "B": "x"}, "allow": []}),
        Value::Null,
    );
    let rows = rows(&command);
    assert!(rows.iter().any(|row| row.contains("env.B")), "{rows:?}");
    assert!(!rows.iter().any(|row| row.contains("env.A")), "{rows:?}");
}

#[test]
fn the_defaults_of_the_three_kinds_and_of_ping_are_left_out() {
    let shown = |kind: &str, target: Value| rows(&item(kind, target, Value::Null));
    for kind in ["cassandra", "oracle", "mssql"] {
        let off = json!({"readOnly": true, "tls": "off", "caFile": null});
        assert!(shown(kind, off).is_empty(), "{kind}");
        let checked = json!({"readOnly": true, "tls": "verify", "caFile": "/srv/ca.pem"});
        assert!(shown(kind, checked).is_empty(), "{kind}");
        let other = json!({"readOnly": false, "tls": "verify", "caFile": null});
        assert_eq!(shown(kind, other), ["readOnly=false", "tls=verify"], "{kind}");
    }
    assert!(shown("command", json!({"ping": null, "pingEvery": 30})).is_empty());
    assert_eq!(
        shown("command", json!({"ping": "status", "pingEvery": 60})),
        ["ping=status", "pingEvery=60"]
    );
}

#[test]
fn the_fields_rules_and_json_of_an_own_target_are_those_of_a_command_target() {
    // The kind of the item is the one whose fields it has: command for an own kind.
    let target = json!({"name": "shop-eu", "program": "shopctl", "args": [], "env": {"SHOP_TOKEN": "SHOP_TOKEN_EU"},
        "description": "eu", "allow": ["orders list", "orders show *"], "block": []});
    let own = item("command", target, Value::Null);
    assert_eq!(rows(&own), ["env.SHOP_TOKEN=SHOP_TOKEN_EU", "description=eu"]);
    assert_eq!(rules_of(&own).unwrap().allow, ["orders list", "orders show *"]);
    assert_eq!(json_of(&own, None)["program"], "[hidden]");
}
