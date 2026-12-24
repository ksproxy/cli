// The cases of test/web-state-parts.test.js, test/credentials.test.js and test/secret-texts.test.js that read
// src/web/project-lines.js, and its recorded answers.
use super::*;
use crate::data::{Own, read_projects};
use crate::fields::json_of;
use crate::tally::feed_tally;
use crate::testing::TempDir;
use ksp_base::answers::{self, is_undefined};
use ksp_base::{Env, js};
use serde_json::{Value, json};

fn kinds() -> Kinds {
    ksp_kinds::all()
}

// The project of an inventory.json with this content.
fn project(inventory: &Value) -> (TempDir, Arc<Project>) {
    let root = TempDir::new();
    std::fs::create_dir(root.join("cfg")).unwrap();
    std::fs::write(root.join("cfg/inventory.json"), js::stringify(inventory)).unwrap();
    let env: Env = [
        ("KSPROXY_CONFIG_DIR".to_string(), root.join("cfg")),
        ("KSPROXY_STATE_DIR".to_string(), root.join("st")),
    ]
    .into();
    let found = read_projects(&kinds(), &env, None);
    (root, Arc::clone(&found.projects[0]))
}

fn watched(project: Arc<Project>, tally: Tally) -> Watched {
    let items = items_of(&kinds(), &project);
    Watched {
        project,
        items,
        forwards: Vec::new(),
        tally,
        view: None,
        session: None,
    }
}

fn item_list(line: &Value) -> &Vec<Value> {
    line["items"].as_array().unwrap()
}

fn names(line: &Value) -> Vec<&str> {
    item_list(line)
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect()
}

fn by_name<'a>(line: &'a Value, name: &str) -> &'a Value {
    item_list(line).iter().find(|item| item["name"] == name).unwrap()
}

fn plain(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(plain).collect(),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(_, one)| !is_undefined(one))
                .map(|(k, v)| (k.clone(), plain(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn answers_as_node() {
    let kinds = kinds();
    answers::check("web.project-lines", "itemsOf", |a| {
        let value = plain(&a[0]);
        let project = Project::recorded(&value);
        let items = items_of(&kinds, &project);
        let targets = value["targets"].as_array().unwrap();
        let pairs: Vec<Value> = items.iter().map(|item| json!([item.key, targets[item.at]])).collect();
        Ok(json!({"$": "map", "v": pairs}))
    });
    answers::check("web.project-lines", "secretsLineOf", |a| {
        let value = plain(&a[0]);
        let project = Arc::new(Project::recorded(&value["project"]));
        let missing = &value["tally"]["missing"]["v"];
        let mut tally = Tally::default();
        for pair in missing.as_array().unwrap() {
            tally.missing.insert(pair[0].as_str().unwrap().into(), pair[1].clone());
        }
        let told = a.get(2).and_then(Value::as_array).map(Vec::as_slice);
        Ok(secrets_line_of(&kinds, &watched(project, tally), a[1] == true, told))
    });
}

fn secret(key: &str) -> Value {
    json!({"from": "secret", "key": key})
}

// test/credentials.test.js
#[test]
fn the_names_of_secrets_of_sources_and_no_file_or_command() {
    let service = |name: &str, more: Value| {
        let mut out = json!({"name": name, "url": format!("https://{name}.example.com"), "allow": ["GET /x"]});
        out.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        out
    };
    let inventory = json!({"targets": {
        "command": [{"name": "c", "program": "echo", "allow": ["a"], "env": {"A": secret("AK"), "B": {"from": "bash", "args": "x"}, "C": {"from": "env", "key": "CK"}}}],
        "ssh": [{"name": "web1", "host": "web1", "allow": ["ls"], "credentials": {"password": secret("PW")}}],
        "elasticsearch": [service("es", json!({"credentials": {"user": "report", "password": {"from": "file", "key": "/keys/es"}}, "tunnel": {"host": "bastion1", "credentials": {"password": secret("BP")}}}))],
        "rabbitmq": [service("mq", json!({"credentials": {"user": "report", "password": secret("MQ")}, "tunnel": {"host": "bastion2", "credentials": {"password": {"from": "bash", "args": "y"}}}}))],
    }});
    let (_root, project) = project(&inventory);
    assert_eq!(project.error, None);
    let line = secrets_line_of(&kinds(), &watched(project, Tally::default()), false, None);
    assert_eq!(names(&line), ["AK", "BP", "CK", "MQ", "PW"]);
}

// test/secret-texts.test.js: the web page: a missing secret of each new text.
#[test]
fn a_missing_secret_of_each_new_text_and_a_variable_of_env() {
    let mut tally = Tally::default();
    let named = |key: &str| format!("secrets {key} is not set; run ksproxy secrets set {key}");
    for (event, target, message) in [
        ("target_skipped", "a", format!("credentials.token: {}", named("AK"))),
        (
            "target_skipped",
            "b",
            "credentials.token: env BK is not set".to_string(),
        ),
        (
            "target_warn",
            "c",
            format!("review is off: credentials.apiKey: {}", named("CK")),
        ),
        ("target_warn", "d", "review is off: env DK is not set".to_string()),
        (
            "target_skipped",
            "i",
            format!("credentials.identityFile: {} --from-file PATH", named("IK")),
        ),
    ] {
        let entry = json!({"event": event, "kind": "http", "target": target, "message": message});
        feed_tally(&mut tally, entry.as_object().unwrap(), Some("http"));
    }
    assert_eq!(
        tally.missing.values().collect::<Vec<_>>(),
        ["AK", "env BK", "CK", "env DK", "file IK"]
    );
    let http = |name: &str, token: Value| json!({"name": name, "baseUrl": format!("https://{name}.example.com/"), "credentials": {"token": token}, "allow": ["GET /x"]});
    let env = |key: &str| json!({"from": "env", "key": key});
    let inventory = json!({"targets": {
        "http": [http("a", secret("AK")), http("b", env("BK")), http("e", env("EK")), http("f", secret("EK")), http("g", json!({"from": "bash", "args": "echo ARGS-MARK"}))],
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["ls"], "credentials": {"identityFile": secret("WK")}}],
    }});
    let (_root, project) = project(&inventory);
    let line = secrets_line_of(&kinds(), &watched(project, tally), true, Some(&[]));
    assert_eq!(by_name(&line, "AK").get("env"), None);
    assert_eq!(by_name(&line, "BK")["env"], true);
    assert_eq!(by_name(&line, "DK")["env"], true);
    // A name that a secret and a variable both use can still be set in the store.
    assert_eq!(by_name(&line, "EK").get("env"), None);
    // What the page makes of these lines (the commands of page/views.js) stays JavaScript.
    assert_eq!(by_name(&line, "BK")["usedBy"], json!([{"kind": "http", "name": "b"}]));
    assert_eq!(by_name(&line, "WK")["file"], true);
    assert_eq!(by_name(&line, "IK")["file"], true);
    assert!(!js::stringify(&line).contains("ARGS-MARK"));
}

// test/secret-texts.test.js: the JSON view names secret and env sources.
#[test]
fn the_json_view_names_secret_and_env_sources_and_never_a_path_or_a_line_of_bash() {
    let raw = json!({"name": "r", "program": "echo", "allow": ["a"], "env": {
        "A": secret("AK"), "B": {"from": "env", "key": "BK"}, "C": {"from": "bash", "args": "echo ARGS-MARK"}, "D": {"from": "file", "key": "/PATH-MARK"}, "E": "plain-text"}});
    let http = json!({"name": "h", "baseUrl": "https://h.example.com/", "allow": ["GET /x"], "credentials": {
        "user": "USER-MARK", "password": {"from": "bash", "args": "echo ARGS-MARK"}, "headers": {"X-Key": {"from": "file", "key": "/PATH-MARK"}}}});
    let mcp =
        json!({"name": "m", "command": ["server"], "allow": ["a"], "env": {"A": secret("AK"), "E": "plain-MARK"}});
    let (_root, project) = project(&json!({"targets": {"command": [raw], "http": [http], "mcp": [mcp]}}));
    let tree = |name: &str, written: &Value| {
        let target = project
            .targets
            .iter()
            .find(|t| t.name.as_deref() == Some(name))
            .unwrap();
        json_of(&target.item, Some(written))
    };
    let (command, web, server) = (tree("r", &raw), tree("h", &http), tree("m", &mcp));
    assert_eq!(
        command["env"],
        json!({"A": {"from": "secret", "key": "AK"}, "B": {"from": "env", "key": "BK"}, "C": {"from": "bash", "args": "[hidden]"}, "D": {"from": "file", "key": "[hidden]"}, "E": "plain-text"})
    );
    assert_eq!(
        web["credentials"],
        json!({"user": "[hidden]", "password": {"from": "bash", "args": "[hidden]"}, "headers": {"X-Key": {"from": "file", "key": "[hidden]"}}})
    );
    assert_eq!(
        server["env"],
        json!({"A": {"from": "secret", "key": "AK"}, "E": "[hidden]"})
    );
    assert!(!js::stringify(&json!([command, web, server])).contains("MARK"));
}

// test/secret-texts.test.js: the files of the tunnels, port forwards and new clusters.
#[test]
fn the_files_of_tunnels_port_forwards_and_new_clusters_that_come_from_the_store() {
    let inventory = json!({
        "portforwards": {
            "ssh": [{"name": "pf", "host": "bastion2.example.com", "to": "db2.example.com:5432", "localPort": 15432, "credentials": {"identityFile": secret("PFKEY")}}],
            "kubernetes": [{"name": "pk", "to": "db.shop.svc:5432", "localPort": 15433, "credentials": {"kubeconfig": secret("PKKUBE")},
                            "tunnel": {"host": "bastion3.example.com", "localPort": 16444, "remote": "192.0.2.1:6443", "credentials": {"identityFile": secret("PKKEY")}}}],
        },
        "targets": {"redis": [{"name": "cache", "host": "db1", "allow": ["GET x"], "tunnel": {"host": "bastion1.example.com", "credentials": {"identityFile": secret("TUNKEY")}}}]},
    });
    let (_root, project) = project(&inventory);
    assert_eq!(project.error, None);
    let line = secrets_line_of(&kinds(), &watched(project, Tally::default()), false, None);
    let files: Vec<(&str, &Value)> = item_list(&line)
        .iter()
        .map(|i| (i["name"].as_str().unwrap(), &i["file"]))
        .collect();
    let yes = json!(true);
    assert_eq!(
        files,
        [("PFKEY", &yes), ("PKKEY", &yes), ("PKKUBE", &yes), ("TUNKEY", &yes)]
    );
}

// test/web-state-parts.test.js
#[test]
fn the_saved_passwords_of_tunnels_routes_and_new_clusters_by_kind_and_name_only() {
    let root = TempDir::new();
    let file = |name: &str| {
        std::fs::write(root.join(name), "apiVersion: v1\n").unwrap();
        root.join(name)
    };
    let inventory = json!({
        "portforwards": {
            "ssh": [
                {"name": "pg", "to": "db1.example.com:5432", "host": "bastion-host-1", "passwordEnv": "PF_PW"},
                {"name": "adm", "to": "adm.example.com:80", "host": "bastion-host-1", "passwordEnv": "PF_PW", "localPort": 18461},
            ],
            "kubernetes": [
                {"name": "rep", "kubeconfig": file("HOSTFILE-kube.yaml"), "to": "rep.rep.svc:8080", "localPort": 18463,
                 "tunnel": {"host": "tunnel-host", "localPort": 18462, "remote": "127.0.0.1:6443", "passwordEnv": "CL_PW"}},
                {"name": "plain", "kubeconfig": file("HOSTFILE-other.yaml"), "to": "rep.rep.svc:8081"},
            ],
        },
        "postgres": [{"name": "bdb", "portforward": "pg", "database": "b", "user": "u", "passwordEnv": "DB_PW", "allow": ["select ..."]}],
        "elasticsearch": [{"name": "es", "url": "http://es.internal.example.com:9200", "userEnv": "ES_U", "passwordEnv": "ES_PW", "allow": ["GET /_cat/..."],
                           "tunnel": {"host": "tunnel-host-3", "passwordEnv": "TUN_PW"}}],
    });
    let (_keep, project) = project(&inventory);
    assert_eq!(project.error, None);
    let line = secrets_line_of(&kinds(), &watched(Arc::clone(&project), Tally::default()), false, None);
    let used = |name: &str| by_name(&line, name)["usedBy"].clone();
    let by = |kind: &str, name: &str| json!({"kind": kind, "name": name});
    assert_eq!(used("TUN_PW"), json!([by("es", "es")]));
    assert_eq!(
        used("PF_PW"),
        json!([by("pg", "bdb"), by("fwd", "pg"), by("fwd", "adm")])
    );
    assert_eq!(used("CL_PW"), json!([by("fwd", "rep")]));
    // A password is typed or stored, never a whole file.
    for name in ["TUN_PW", "PF_PW", "CL_PW"] {
        assert!(by_name(&line, name).get("file").is_none(), "{name}");
    }
    assert!(!names(&line).contains(&"ES_U"), "a user name variable is no secret");
    assert_eq!(used("DB_PW"), json!([by("pg", "bdb")]));
    let text = js::stringify(&line);
    for word in ["bastion", "tunnel-host", "HOSTFILE"] {
        assert!(!text.contains(word), "{word}");
    }
    // A project whose file is not valid has no inventory: no name from a route.
    let mut w = watched(Arc::clone(&project), Tally::default());
    w.project = Arc::new(project.copied("x"));
    let line = secrets_line_of(&kinds(), &w, false, None);
    assert_eq!(names(&line), ["DB_PW", "ES_PW"]);
}

#[test]
fn what_start_told_a_missing_line_and_the_state_of_each_secret() {
    let inventory = json!({"targets": {"redis": [
        {"name": "a", "host": "db1", "passwordEnv": "B_PW"}, {"name": "b", "host": "db1", "passwordEnv": "C_PW"},
    ]}});
    let (_root, project) = project(&inventory);
    let mut tally = Tally::default();
    tally.missing.insert("redis:a".into(), "B_PW".into());
    let told = [
        json!({"name": "Z_ONLY", "source": "env", "since": null}),
        json!({"name": "a_PW_", "source": "typed", "since": null}),
        json!({"name": "B_PW", "source": "store", "since": "2026-01-02"}),
    ];
    let mut w = watched(project, tally);
    let line = secrets_line_of(&kinds(), &w, true, Some(&told));
    let states: Vec<(&str, &Value, &Value)> = item_list(&line)
        .iter()
        .map(|i| (i["name"].as_str().unwrap(), &i["state"], &i["source"]))
        .collect();
    // A name is put in order without regard to its case.
    assert_eq!(
        states.iter().map(|s| s.0).collect::<Vec<_>>(),
        ["a_PW_", "B_PW", "C_PW", "Z_ONLY"]
    );
    assert_eq!(states[0].1, "set");
    assert_eq!((states[1].1, states[1].2), (&json!("missing"), &json!("store")));
    assert_eq!(states[2].1, "not used");
    assert_eq!(states[3].1, "set");
    w.tally = Tally::default();
    let not_known = secrets_line_of(&kinds(), &w, false, None);
    assert!(item_list(&not_known).iter().all(|i| i["state"].is_null()));
}

#[test]
fn the_names_of_secrets_stand_in_the_order_of_localecompare() {
    // What `[...].sort((a, b) => a.localeCompare(b))` of Node 24 gives for these.
    let want = [
        "_", "_a", "0a", "1", "a", "A", "a_", "a_b", "A_B", "a1", "ab", "aB", "Ab", "AB", "b", "B", "P1", "PG_",
        "PG_PASS", "PGPASS", "z", "Z",
    ];
    let mut got: Vec<&str> = want.to_vec();
    got.reverse();
    got.sort_by(|a, b| compare_names(a, b));
    assert_eq!(got, want);
}

#[test]
fn the_text_of_an_error_names_no_path_and_no_value() {
    assert_eq!(error_text(None), None);
    assert_eq!(
        error_text(Some("cannot read inventory /x: EACCES")),
        Some("cannot read the inventory")
    );
    assert_eq!(
        error_text(Some("inventory not found: /x")),
        Some("cannot read the inventory")
    );
    assert_eq!(error_text(Some("inventory /x is not valid JSON")), Some("not valid"));
    assert_eq!(out_name(None), "default");
    assert_eq!(label_of(&kinds(), "kubernetes"), "kube");
}

// Two raw entries of one name, two targets of one name in a session, and a name with a sign that no inventory takes.
#[test]
fn of_two_of_one_key_the_later_counts_in_the_place_of_the_first() {
    let (_root, project) = project(
        &json!({"ssh": [{"name": "web1", "description": "a", "host": 1}, {"name": "db1", "host": 1}, {"name": "web1", "host": 2}]}),
    );
    let items = items_of(&kinds(), &project);
    assert_eq!(
        items.iter().map(|item| item.key.as_str()).collect::<Vec<_>>(),
        ["ssh:web1", "ssh:db1"]
    );
    assert_eq!(items[0].at, 2);
    assert_eq!(compare_names("a-b", "a_b"), Ordering::Greater);
}

fn view(word: &'static str, pid: Option<i32>, targets: &[(&str, &'static str)]) -> Arc<View> {
    let targets = targets.iter().map(|&(name, state)| TargetView {
        kind: "ssh".into(),
        name: name.into(),
        state,
        other_rules: false,
        own: None,
    });
    Arc::new(View::stand_in(word, pid, targets.collect()))
}

fn state_and_since(line: &Value) -> (Value, Value) {
    (line["state"].clone(), line["since"].clone())
}

// The state of a target comes from the session file while the session runs, from the log only while it opens, and the
// start of the session is the time only of a state that is known.
#[test]
fn where_the_state_of_a_target_comes_from() {
    let (_root, project) = project(&json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": []}]}));
    let mut tally = Tally::default();
    let up = json!({"event": "target_up", "kind": "ssh", "target": "web1", "ts": "2026-01-01T00:00:00Z"});
    feed_tally(&mut tally, up.as_object().unwrap(), None);
    let mut w = watched(project, tally);
    w.view = Some(view(words::STOPPED, None, &[]));
    assert_eq!(
        state_and_since(&target_lines(&kinds(), &w)[0]),
        (Value::Null, Value::Null)
    );
    w.view = Some(view(words::OPENING, None, &[]));
    assert_eq!(target_lines(&kinds(), &w)[0]["state"], "up");
    w.view = Some(view(words::HERE, Some(1), &[]));
    assert_eq!(
        state_and_since(&target_lines(&kinds(), &w)[0]),
        (Value::Null, Value::Null)
    );
}

#[test]
fn each_target_of_the_file_and_of_the_session_once_and_the_description_of_each() {
    let (_root, project) = project(&json!({"ssh": [
        {"name": "web1", "host": "web1.example.com", "description": "web box", "allow": []},
        {"name": "db1", "host": "db1.example.com", "allow": []},
    ]}));
    let mut w = watched(project, Tally::default());
    w.view = Some(view(words::HERE, Some(1), &[("web1", "up"), ("extra", "down")]));
    let lines = target_lines(&kinds(), &w);
    let shown: Vec<(&Value, &Value)> = lines.iter().map(|line| (&line["name"], &line["description"])).collect();
    assert_eq!(
        shown,
        [
            (&json!("web1"), &json!("web box")),
            (&json!("db1"), &Value::Null),
            (&json!("extra"), &Value::Null),
        ]
    );
    w.items.clear();
    assert_eq!(target_lines(&kinds(), &w).len(), 2);
}

#[test]
fn the_target_lines_of_own_targets_say_their_label_and_the_kind_that_the_page_treats_them_as() {
    let recorded = Project::recorded(&json!({"name": null, "error": null, "targets": [
        {"kind": "shop", "label": "shop", "base": "command", "name": "shop-eu", "raw": null,
         "target": {"name": "shop-eu", "env": {"SHOP_TOKEN": "SHOP_TOKEN_EU"}, "description": "eu", "allow": [], "block": []}},
    ]}));
    let mut w = watched(Arc::new(recorded), Tally::default());
    let gone = TargetView {
        kind: "shop".into(),
        name: "old".into(),
        state: "up",
        other_rules: true,
        own: Some(Own {
            label: "sh".into(),
            base: "command".into(),
        }),
    };
    w.view = Some(Arc::new(View::stand_in(words::HERE, Some(10_001), vec![gone])));
    let lines = target_lines(&kinds(), &w);
    let shown: Vec<_> = lines
        .iter()
        .map(|line| json!([line["kind"], line["like"], line["name"]]))
        .collect();
    assert_eq!(shown, [json!(["shop", "cmd", "shop-eu"]), json!(["sh", "cmd", "old"])]);
    let secrets = secrets_line_of(&kinds(), &w, false, None);
    assert_eq!(
        secrets["items"][0]["usedBy"],
        json!([{"kind": "shop", "name": "shop-eu"}])
    );
}
