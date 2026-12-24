// test/web-data.test.js and the recorded answers of src/web/data.js.
use super::words::{CLOSING, ELSEWHERE, HERE, NO_REQUESTS, OPENING, STOPPED};
use super::*;
use crate::testing::TempDir;
use ksp_base::answers::{self, is_undefined};
use ksp_base::paths::{self, with_project};
use ksp_base::{js, time};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

fn kinds() -> Kinds {
    ksp_kinds::all()
}

fn web1() -> Value {
    json!({"name": "web1", "host": "web1.example.com", "allow": ["uptime"]})
}

fn db1() -> Value {
    json!({"name": "db1", "host": "192.0.2.10", "allow": ["uptime"], "block": ["rm *"]})
}

fn app1() -> Value {
    json!({"name": "app1", "host": "192.0.2.11", "allow": ["uptime"]})
}

fn api() -> Value {
    json!({"name": "api", "baseUrl": "https://web1.example.com/", "allow": ["GET /status"], "tunnel": {
        "host": "bastion1", "jumps": ["ssh bastion2"], "identityFile": "/home/someone/.ssh/id_bastion", "options": ["ServerAliveInterval=30"]}})
}

fn with(value: Value, more: Value) -> Value {
    let mut out = value;
    for (key, value) in more.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

// A config folder and a state folder of their own. "default" is inventory.json, any other name projects/NAME.json.
struct World {
    _root: TempDir,
    env: Env,
}

fn world_in(projects: &[(&str, Value)], state: &str) -> World {
    let root = TempDir::new();
    let env: Env = [
        ("KSPROXY_CONFIG_DIR".to_string(), root.join("config")),
        ("KSPROXY_STATE_DIR".to_string(), root.join(state)),
    ]
    .into();
    let world = World { _root: root, env };
    for (name, raw) in projects {
        world.write_inventory((*name != "default").then_some(*name), raw);
    }
    world
}

fn world() -> World {
    world_in(&[("shop", json!({"ssh": [web1()]}))], "state")
}

impl World {
    fn own(&self, name: Option<&str>) -> Env {
        with_project(&self.env, name)
    }

    // A text is written as it is.
    fn write_inventory(&self, name: Option<&str>, raw: &Value) -> String {
        let file = paths::inventory_path(&self.own(name)).unwrap();
        std::fs::create_dir_all(js::path::dirname(&file)).unwrap();
        let text = raw.as_str().map_or_else(|| js::stringify(raw), str::to_owned);
        std::fs::write(&file, text).unwrap();
        file
    }

    fn config(&self, more: &str) -> String {
        format!("{}/{more}", self.env["KSPROXY_CONFIG_DIR"])
    }

    fn log(&self, name: &str) -> String {
        paths::audit_log_path(&self.own(Some(name))).unwrap()
    }

    fn older_log(&self, name: &str, stamp: &str) -> String {
        format!("{}/audit-{stamp}.log", paths::log_dir(&self.own(Some(name))).unwrap())
    }

    fn append(&self, file: &str, entries: &[Value]) {
        std::fs::create_dir_all(js::path::dirname(file)).unwrap();
        let mut text = std::fs::read(file).unwrap_or_default();
        for entry in entries {
            match entry.as_str() {
                Some(line) => text.extend_from_slice(line.as_bytes()),
                None => text.extend_from_slice(format!("{}\n", js::stringify(entry)).as_bytes()),
            }
        }
        std::fs::write(file, text).unwrap();
    }

    fn say(&self, name: &str, entries: &[Value]) {
        self.append(&self.log(name), entries);
    }

    fn session(&self, name: Option<&str>, session: &Value) -> String {
        let dir = paths::session_dir(&self.own(name)).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let file = format!("{dir}/session.json");
        let text = session.as_str().map_or_else(|| js::stringify(session), str::to_owned);
        std::fs::write(&file, text).unwrap();
        file
    }

    fn projects(&self) -> Arc<Projects> {
        read_projects(&kinds(), &self.env, None)
    }

    fn project(&self, name: &str) -> Arc<Project> {
        let found = self
            .projects()
            .projects
            .iter()
            .find(|p| p.name.as_deref() == Some(name))
            .cloned();
        found.unwrap()
    }

    async fn view_of(&self, project: &Project, options: ViewOptions<'_>) -> View {
        session_view(&kinds(), &self.env, project, options).await
    }

    async fn view(&self, name: &str) -> View {
        self.view_of(&self.project(name), ViewOptions::default()).await
    }

    async fn after(&self, project: &Project, last: &View) -> View {
        self.view_of(
            project,
            ViewOptions {
                last: Some(last),
                ..ViewOptions::default()
            },
        )
        .await
    }

    fn socket(&self, name: &str) -> String {
        std::fs::create_dir_all(paths::socket_dir(&self.own(Some(name))).unwrap()).unwrap();
        paths::control_socket_path(&self.own(Some(name))).unwrap()
    }
}

// A server on the control socket. It counts its connections and keeps what it reads; with `answer` it says a line.
fn server(socket: &str, answer: bool) -> (Arc<AtomicUsize>, Arc<std::sync::Mutex<Vec<u8>>>) {
    let listener = UnixListener::from_std({
        let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        listener
    })
    .unwrap();
    let connections = Arc::new(AtomicUsize::new(0));
    let read = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (count, seen) = (Arc::clone(&connections), Arc::clone(&read));
    tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((mut conn, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let mut bytes = [0; 64];
            let n = conn.read(&mut bytes).await.unwrap_or(0);
            seen.lock().unwrap().extend_from_slice(&bytes[..n]);
            if answer {
                conn.write_all(b"{}\n").await.ok();
            }
            open.push(conn);
        }
    });
    (connections, read)
}

// The pid of a process that has ended.
fn dead_pid() -> i32 {
    let mut command = ksp_base::exec::command("/bin/sh", &Env::default());
    command.arg("-c").arg("exit 0");
    let mut child = command.spawn().unwrap();
    let pid = child.id() as i32;
    child.wait().unwrap();
    pid
}

fn me() -> u32 {
    std::process::id()
}

fn ago(ms: i64) -> String {
    time::iso_string(time::now_ms() - ms)
}

fn ready(ts: String) -> Value {
    json!({"ts": ts, "event": "session_start", "pid": me(), "targets": [], "message": "0 targets"})
}

fn opening(ts: String, target: &str) -> Value {
    json!({"ts": ts, "event": "target_opening", "kind": "ssh", "target": target, "message": "web1.example.com"})
}

fn closing(ts: String) -> Value {
    json!({"ts": ts, "event": "session_closing", "message": "Ctrl-C"})
}

fn closed(ts: String) -> Value {
    json!({"ts": ts, "event": "session_end", "ok": 0, "failed": 0, "denied": 0, "message": "0 calls: 0 ok, 0 failed, 0 denied"})
}

fn line(event: &str, target: &str, ts: String) -> Value {
    json!({"ts": ts, "event": event, "kind": "ssh", "target": target})
}

fn said(event: &str, target: &str, ts: String, message: &str) -> Value {
    with(line(event, target, ts), json!({"message": message}))
}

fn call(ts: String) -> Value {
    json!({"ts": ts, "tool": "ssh_exec", "target": "web1", "argv": ["uptime"], "decision": "allowed", "exitCode": 0})
}

fn record(name: &str) -> Value {
    json!({"kind": "ssh", "name": name, "description": "", "allow": ["uptime"], "host": "web1.example.com", "state": "up"})
}

fn live(targets: Value) -> Value {
    json!({"version": 1, "project": "shop", "pid": me(), "startedAt": ago(60000), "targets": targets})
}

fn states(view: &View) -> Vec<(&str, &str)> {
    view.targets.iter().map(|t| (t.name.as_str(), t.state)).collect()
}

fn rules(view: &View) -> Vec<(&str, bool)> {
    view.targets.iter().map(|t| (t.name.as_str(), t.other_rules)).collect()
}

fn target_view(name: &str, state: &'static str, other_rules: bool) -> TargetView {
    TargetView {
        kind: "ssh".into(),
        name: name.into(),
        state,
        other_rules,
        own: None,
    }
}

// Every field of a view but what it keeps for the next call.
fn shown(view: &View) -> impl PartialEq + std::fmt::Debug + '_ {
    (
        &view.project,
        view.word,
        view.pid,
        &view.started_at,
        &view.targets,
        view.more_targets,
        view.calls,
        &view.last_call,
    )
}

#[test]
fn answers_as_node() {
    let kinds = kinds();
    // The recorded calls name folders of the recording, which are not there.
    let env = |value: &Value| -> Env {
        value
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect()
    };
    answers::check("web.data", "readProjects", |a| {
        let found = read_projects(&kinds, &env(&a[0]), None);
        assert!(found.projects.is_empty());
        Ok(json!({"projects": [], "problem": found.problem}))
    });
    answers::check("web.data", "sessionTargets", |a| {
        let project = Project {
            name: a[1]["name"].as_str().map(str::to_owned),
            file: String::new(),
            log_file: String::new(),
            stamp: None,
            error: None,
            targets: Vec::new(),
            inventory: None,
        };
        assert!(session_targets(&kinds, &env(&a[0]), &project).is_empty());
        Ok(json!([]))
    });
    answers::check("web.data", "newLogTally", |_| Ok(tally_value(&Tally::default())));
    answers::check("web.data", "feedLogTally", |a| {
        let mut tally = tally_of(&a[0]);
        feed(&mut tally, a[1].as_object().unwrap());
        a[0] = tally_value(&tally);
        Ok(json!({"$": "undefined"}))
    });
    answers::check("web.data", "writtenOf", |a| {
        assert!(a[0].get("target").is_none_or(|t| t.is_null() || is_undefined(t)));
        Ok(Value::Null)
    });
    answers::check("web.data", "inventoryOf", |_| Ok(Value::Null));
}

fn tally_value(tally: &Tally) -> Value {
    assert!(tally.targets.is_empty() && tally.attempt.is_empty());
    json!({"marker": tally.marker, "pid": tally.pid, "calls": tally.calls, "lastCall": tally.last_call,
           "targets": {"$": "map", "v": []}, "attempt": {"$": "map", "v": []}})
}

fn tally_of(value: &Value) -> Tally {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    Tally {
        marker: text("marker"),
        pid: Some(value["pid"].clone()).filter(|pid| !pid.is_null()),
        calls: value["calls"].as_u64().unwrap(),
        last_call: text("lastCall"),
        ..Tally::default()
    }
}

#[test]
fn the_limits_and_the_words() {
    assert_eq!(MAX_TARGETS, 1000);
    assert_eq!(CONTROL_WAIT.as_millis(), 1000);
    assert_eq!(FOLLOW.as_millis(), 500);
    assert_eq!(MAX_READ_BYTES, 8 * 1024 * 1024);
    assert_eq!(
        [HERE, ELSEWHERE, NO_REQUESTS, CLOSING, OPENING, STOPPED],
        [
            "running here",
            "running elsewhere",
            "running, takes no requests",
            "closing",
            "opening elsewhere",
            "stopped"
        ]
    );
}

#[test]
fn no_project_at_all_is_a_valid_answer() {
    let w = world_in(&[], "state");
    let found = w.projects();
    assert!(found.projects.is_empty() && found.problem.is_none());
    std::fs::create_dir_all(w.config("projects")).unwrap();
    let found = w.projects();
    assert!(found.projects.is_empty() && found.problem.is_none());
}

#[test]
fn every_inventory_file_with_its_targets_and_whether_each_has_a_tunnel() {
    let w = world_in(
        &[
            ("default", json!({"ssh": [web1()]})),
            ("shop", json!({"ssh": [web1()], "http": [api()]})),
        ],
        "state",
    );
    w.write_inventory(None, &json!({"ssh": [web1()]}));
    std::fs::write(w.config("projects/default.json"), "{}").unwrap();
    std::fs::write(w.config("projects/Bad Name.json"), "{}").unwrap();
    let found = w.projects();
    assert_eq!(found.problem, None);
    let names: Vec<Option<&str>> = found.projects.iter().map(|p| p.name.as_deref()).collect();
    assert_eq!(names, [None, Some("shop")]);
    let (first, shop) = (&found.projects[0], &found.projects[1]);
    assert_eq!(first.file, paths::inventory_path(&w.own(None)).unwrap());
    assert_eq!(first.log_file, paths::audit_log_path(&w.own(None)).unwrap());
    assert_eq!(shop.file, paths::inventory_path(&w.own(Some("shop"))).unwrap());
    assert_eq!(shop.log_file, w.log("shop"));
    assert_eq!(shop.error, None);
    assert!(shop.stamp.is_some());
    let targets: Vec<_> = shop
        .targets
        .iter()
        .map(|t| (t.item.kind.as_str(), t.name.as_deref(), t.item.raw.is_some(), t.tunnel))
        .collect();
    assert_eq!(
        targets,
        [("ssh", Some("web1"), false, false), ("http", Some("api"), false, true)]
    );
    let target = |i: usize| shop.targets[i].item.target.as_ref().unwrap();
    assert_eq!(target(0)["host"], "web1.example.com");
    assert_eq!(target(0)["block"], json!([]));
    assert_eq!(target(1)["baseUrl"], "https://web1.example.com/");
    // Nothing of the tunnel is in the data.
    for t in &shop.targets {
        let text = js::stringify(&Value::Object(t.item.target.clone().unwrap()));
        for piece in ["bastion", "id_bastion", "ServerAliveInterval"] {
            assert!(!text.contains(piece), "{piece}");
        }
    }
}

#[test]
fn written_is_the_entry_of_a_valid_target_as_the_file_has_it() {
    let entry = with(web1(), json!({"identityFile": "/home/someone/later1"}));
    let w = world_in(&[("shop", json!({"ssh": [entry], "http": [api()]}))], "state");
    let shop = w.project("shop");
    assert_eq!(shop.targets[0].written().cloned(), entry.as_object().cloned());
    assert_eq!(shop.targets[1].written().cloned(), api().as_object().cloned());
    let broken = world_in(&[("shop", json!({"ssh": [{"name": "web1", "host": 5}]}))], "state");
    assert!(broken.project("shop").targets[0].written().is_none());
}

#[test]
fn a_target_with_a_portforward_has_its_name_and_a_tunnel_and_the_entries_are_no_targets() {
    let shop = json!({
        "portforwards": {
            "ssh": [
                {"name": "shop-way", "to": "db7.example.com:5432", "host": "bastion7"},
                {"name": "admin-ui", "to": "web7.example.com:8080", "host": "bastion7", "localPort": 18080},
                {"name": "web-way", "target": "web1", "to": "web7.example.com:8081"},
            ],
            "kubernetes": [{"name": "reports", "kubeconfig": "~/.kube/reports7.yaml", "to": "reports.reports.svc:8080", "localPort": 18081}],
        },
        "ssh": [web1()],
        "postgres": [{"name": "orders", "portforward": "shop-way", "database": "orders", "user": "agent_ro", "passwordEnv": "PG_PASS", "allow": ["select 1"]}],
    });
    let w = world_in(&[("shop", shop), ("old", json!("{ broken"))], "state");
    let found = w.projects();
    let (old, shop) = (&found.projects[0], &found.projects[1]);
    let targets: Vec<_> = shop
        .targets
        .iter()
        .map(|t| {
            (
                t.item.kind.as_str(),
                t.name.as_deref().unwrap(),
                t.tunnel,
                t.item.forward.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        targets,
        [
            ("ssh", "web1", false, None),
            ("postgres", "orders", true, Some("shop-way"))
        ]
    );
    assert!(old.targets.is_empty());
}

#[tokio::test]
async fn a_broken_inventory_has_the_error_of_list_in_place_of_its_targets() {
    let many: Vec<Value> = (0..MAX_TARGETS + 500)
        .map(|i| json!({"name": format!("t{i}")}))
        .collect();
    let w = world_in(
        &[
            ("shop", json!({"ssh": [web1()]})),
            ("billing", json!("{ \"ssh\": [")),
            (
                "ops",
                json!({"nope": true, "ssh": [web1(), 5, {"name": 42}, {"name": "x".repeat(200)}], "http": "not a list"}),
            ),
            ("lists", json!("[1, 2]")),
            ("many", json!({"ssh": many})),
        ],
        "state",
    );
    std::fs::create_dir(w.config("projects/folder.json")).unwrap();
    let locked = w.write_inventory(Some("locked"), &json!({"ssh": [web1()]}));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads any file.
    let root = std::fs::read(&locked).is_ok();
    let found = w.projects();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
    let by_name = |name: &str| found.projects.iter().find(|p| p.name.as_deref() == Some(name)).unwrap();
    let names: Vec<&str> = found.projects.iter().map(|p| p.name.as_deref().unwrap()).collect();
    assert_eq!(names, ["billing", "folder", "lists", "locked", "many", "ops", "shop"]);
    assert_eq!(by_name("shop").error, None);
    let error = |name: &str| by_name(name).error.clone().unwrap();
    assert!(
        error("billing").contains("is not valid JSON at line 1"),
        "{}",
        error("billing")
    );
    assert!(error("ops").contains("unknown key \"nope\""));
    assert!(error("lists").contains("top level must be an object"));
    assert!(error("folder").contains("is not a regular file"));
    if !root {
        assert!(error("locked").starts_with("cannot read inventory"));
    }
    let ops: Vec<_> = by_name("ops")
        .targets
        .iter()
        .map(|t| {
            (
                t.item.kind.clone(),
                t.name.clone(),
                t.item.target.is_none(),
                t.item.raw.clone().map(Value::Object),
                t.tunnel,
            )
        })
        .collect();
    let x = "x".repeat(200);
    assert_eq!(
        ops,
        [
            ("ssh".into(), Some("web1".into()), true, Some(web1()), false),
            ("ssh".into(), None, true, Some(json!({"name": 42})), false),
            (
                "ssh".into(),
                Some(format!("{}…", "x".repeat(63))),
                true,
                Some(json!({"name": x})),
                false
            ),
        ]
    );
    for name in ["billing", "lists", "folder"] {
        assert!(by_name(name).targets.is_empty(), "{name}");
    }
    assert_eq!(by_name("many").targets.len(), MAX_TARGETS);
    assert_eq!(by_name("many").targets.last().unwrap().name.as_deref(), Some("t999"));
}

#[test]
fn a_projects_folder_that_cannot_be_read_is_a_problem() {
    let w = world_in(
        &[
            ("default", json!({"ssh": [web1()]})),
            ("shop", json!({"ssh": [web1()]})),
        ],
        "state",
    );
    let first = w.projects();
    let folder = w.config("projects");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&folder).is_ok() {
        // Root reads any folder.
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    let second = read_projects(&kinds(), &w.env, Some(&first));
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    let problem = second.problem.clone().unwrap();
    assert!(
        problem.starts_with("cannot read ") && problem.contains("projects: "),
        "{problem}"
    );
    assert_eq!(second.projects.len(), 1);
    assert!(Arc::ptr_eq(&second.projects[0], &first.projects[0]));
}

#[test]
fn with_the_last_result_only_a_file_that_changed_is_read_again() {
    let shop = json!({"ssh": [web1()]});
    let w = world_in(
        &[
            ("default", shop.clone()),
            ("billing", shop.clone()),
            ("shop", shop.clone()),
        ],
        "state",
    );
    let again = |last: &Arc<Projects>| read_projects(&kinds(), &w.env, Some(last));
    let same = |a: &Arc<Project>, b: &Arc<Project>| Arc::ptr_eq(a, b);
    let first = w.projects();
    assert!(Arc::ptr_eq(&again(&first), &first));
    w.write_inventory(Some("shop"), &json!({"ssh": [web1(), app1()]}));
    let second = again(&first);
    assert!(!Arc::ptr_eq(&second, &first));
    assert!(same(&second.projects[0], &first.projects[0]) && same(&second.projects[1], &first.projects[1]));
    assert!(!same(&second.projects[2], &first.projects[2]));
    let names = |p: &Project| p.targets.iter().map(|t| t.name.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(names(&second.projects[2]), ["web1", "app1"]);
    assert!(Arc::ptr_eq(&again(&second), &second));
    w.write_inventory(Some("ops"), &shop);
    let third = again(&second);
    let listed = |found: &Projects| found.projects.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    let of = |list: &[&str]| {
        std::iter::once(None)
            .chain(list.iter().map(|n| Some((*n).to_string())))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(&third), of(&["billing", "ops", "shop"]));
    assert!(same(&third.projects[3], &second.projects[2]));
    std::fs::remove_file(paths::inventory_path(&w.own(Some("ops"))).unwrap()).unwrap();
    let fourth = again(&third);
    assert_eq!(listed(&fourth), of(&["billing", "shop"]));
    // A link to a file that is not there has no stamp: it is read each time.
    std::os::unix::fs::symlink(w.config("nowhere.json"), w.config("projects/gone.json")).unwrap();
    let fifth = again(&fourth);
    let gone = |found: &Projects| {
        found
            .projects
            .iter()
            .find(|p| p.name.as_deref() == Some("gone"))
            .cloned()
            .unwrap()
    };
    assert_eq!(gone(&fifth).stamp, None);
    assert!(gone(&fifth).error.clone().unwrap().starts_with("inventory not found: "));
    let sixth = again(&fifth);
    assert!(!Arc::ptr_eq(&sixth, &fifth));
    assert_eq!(gone(&sixth).error, gone(&fifth).error);
    assert_eq!(listed(&sixth), listed(&fifth));
}

#[tokio::test]
async fn a_project_that_never_ran_is_stopped() {
    let w = world();
    let view = w.view("shop").await;
    let none: (Option<i32>, Option<String>, Vec<TargetView>, usize, u64, Option<String>) =
        (None, None, Vec::new(), 0, 0, None);
    assert_eq!((view.project.as_deref(), view.word), (Some("shop"), STOPPED));
    assert_eq!(
        (
            view.pid,
            view.started_at.clone(),
            view.targets.clone(),
            view.more_targets,
            view.calls,
            view.last_call.clone()
        ),
        none
    );
}

#[tokio::test]
async fn a_session_that_died_and_left_its_files_is_stopped() {
    let w = world();
    let at = ago(5000);
    w.say(
        "shop",
        &[opening(ago(1000), "web1"), ready(ago(60000)), call(at.clone())],
    );
    w.session(
        Some("shop"),
        &with(live(json!([record("web1")])), json!({"pid": dead_pid()})),
    );
    let view = w.view("shop").await;
    assert_eq!((view.word, view.pid, view.targets.len()), (STOPPED, None, 0));
    assert_eq!((view.calls, view.last_call.clone()), (1, Some(at)));
}

#[tokio::test]
async fn running_elsewhere_when_the_process_lives_and_the_control_socket_answers_which_gets_no_request() {
    let w = world();
    w.say("shop", &[opening(ago(1000), "web1"), ready(ago(60000))]);
    let started = ago(60000);
    w.session(
        Some("shop"),
        &with(live(json!([record("web1")])), json!({"startedAt": started})),
    );
    let (connections, read) = server(&w.socket("shop"), true);
    let view = w.view("shop").await;
    assert_eq!(
        (view.word, view.pid, view.started_at.clone()),
        (ELSEWHERE, Some(me() as i32), Some(started))
    );
    assert_eq!(view.targets, [target_view("web1", "up", false)]);
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    // The line sent is empty, which is no request.
    assert_eq!(*read.lock().unwrap(), b"\n");
}

#[tokio::test]
async fn running_takes_no_requests_when_the_control_socket_does_not_answer() {
    let w = world();
    w.say("shop", &[ready(ago(60000))]);
    w.session(Some("shop"), &live(json!([record("web1")])));
    assert_eq!(w.view("shop").await.word, NO_REQUESTS);
    // A socket that takes the connection and never answers: the wait ends at its limit.
    let (connections, _) = server(&w.socket("shop"), false);
    let options = ViewOptions {
        wait: Duration::from_millis(50),
        ..ViewOptions::default()
    };
    let view = w.view_of(&w.project("shop"), options).await;
    assert_eq!(view.word, NO_REQUESTS);
    assert_eq!(states(&view), [("web1", "up")]);
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    // A state folder so long that no control socket can be made there.
    let long = world_in(&[("shop", json!({"ssh": [web1()]}))], &"x".repeat(120));
    long.session(Some("shop"), &live(json!([record("web1")])));
    assert!(
        paths::control_socket_path(&long.own(Some("shop")))
            .unwrap_err()
            .starts_with("socket path too long")
    );
    assert_eq!(long.view("shop").await.word, NO_REQUESTS);
}

#[tokio::test]
async fn running_here_for_a_project_of_this_screen_the_default_too() {
    let w = world_in(
        &[
            ("default", json!({"ssh": [web1()]})),
            ("shop", json!({"ssh": [web1()]})),
        ],
        "state",
    );
    let mut session = live(json!([record("web1")]));
    session.as_object_mut().unwrap().shift_remove("project");
    w.session(None, &session);
    let here = |names: &[Option<&str>]| ViewOptions {
        here: names.iter().map(|n| n.map(str::to_owned)).collect(),
        ..ViewOptions::default()
    };
    let default = w.projects().projects[0].clone();
    let view = w.view_of(&default, here(&[None])).await;
    assert_eq!((view.project.clone(), view.word), (None, HERE));
    assert_eq!(states(&view), [("web1", "up")]);
    // A start of this process that has not written its session file yet.
    let opened = w.view_of(&w.project("shop"), here(&[Some("shop"), None])).await;
    assert_eq!((opened.word, opened.targets.len()), (HERE, 0));
    assert_eq!(w.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn closing_after_a_closing_line_and_stopped_after_closed() {
    let w = world();
    w.say("shop", &[ready(ago(60000)), call(ago(100)), closing(ago(500))]);
    w.session(Some("shop"), &live(json!([record("web1")])));
    let (connections, _) = server(&w.socket("shop"), true);
    let view = w.view("shop").await;
    assert_eq!((view.word, view.calls), (CLOSING, 1));
    assert_eq!(states(&view), [("web1", "up")]);
    assert_eq!(
        connections.load(Ordering::SeqCst),
        0,
        "not asked once the session is closing"
    );
    std::fs::remove_file(format!(
        "{}/session.json",
        paths::session_dir(&w.own(Some("shop"))).unwrap()
    ))
    .unwrap();
    assert_eq!(w.view("shop").await.word, CLOSING);
    w.say("shop", &[closed(ago(400))]);
    assert_eq!(w.view("shop").await.word, STOPPED);
    // A session file that is left over after CLOSED does not run.
    w.session(Some("shop"), &live(json!([record("web1")])));
    let left = w.view("shop").await;
    assert_eq!((left.word, left.pid, left.targets.len()), (STOPPED, None, 0));
}

#[tokio::test]
async fn opening_elsewhere_after_an_opening_line_without_ready() {
    let w = world();
    w.say(
        "shop",
        &[
            ready(ago(9000)),
            closing(ago(8000)),
            closed(ago(7000)),
            opening(ago(1000), "web1"),
        ],
    );
    let view = w.view("shop").await;
    assert_eq!((view.word, view.targets.len()), (OPENING, 0));
    w.say("shop", &[ready(ago(60000))]);
    assert_eq!(w.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn a_start_that_ended_without_ready_every_target_skipped_is_stopped() {
    let targets = json!({"ssh": [web1(), db1()]});
    let w = world_in(&[("shop", targets.clone())], "state");
    let hour = 3_600_000;
    w.say(
        "shop",
        &[
            ready(ago(hour + 9000)),
            closing(ago(hour + 8000)),
            closed(ago(hour + 7000)),
            said("target_warn", "web1", ago(hour + 3000), "the allow list is empty"),
            opening(ago(hour + 2900), "web1"),
            said("target_warn", "web1", ago(hour + 2800), "no certificate check"),
            said("target_skipped", "web1", ago(hour + 2700), "port 2222 is also used"),
            opening(ago(hour + 2600), "db1"),
            said("target_skipped", "db1", ago(hour + 2500), "secret not found"),
        ],
    );
    let project = w.project("shop");
    let failed = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!(failed.word, STOPPED);
    w.say(
        "shop",
        &[
            opening(ago(3000), "web1"),
            said("target_skipped", "web1", ago(2900), "port 2222 is also used"),
            opening(ago(2800), "db1"),
        ],
    );
    let next = w.after(&project, &failed).await;
    assert_eq!(next.word, OPENING);
    assert_eq!(w.view_of(&project, ViewOptions::default()).await.word, OPENING);
    w.say("shop", &[line("target_up", "db1", ago(2700))]);
    assert_eq!(w.after(&project, &next).await.word, OPENING);
    let other = world_in(&[("shop", targets)], "state");
    other.say(
        "shop",
        &[
            opening(ago(3000), "web1"),
            said("target_warn", "web1", ago(2900), "the server is old"),
            opening(ago(2800), "db1"),
            said("target_skipped", "db1", ago(2700), "secret not found"),
        ],
    );
    assert_eq!(other.view("shop").await.word, OPENING);
}

#[tokio::test]
async fn a_start_may_still_connect_to_the_first_servers_of_its_tunnels() {
    let w = world_in(&[("shop", json!({"ssh": [web1()], "http": [api()]}))], "state");
    let http = |event: &str, ts: String| json!({"ts": ts, "event": event, "kind": "http", "target": "api"});
    w.say(
        "shop",
        &[
            opening(ago(3000), "web1"),
            said("target_skipped", "web1", ago(2900), "port 2222 is also used"),
        ],
    );
    let project = w.project("shop");
    let first = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!(first.word, OPENING);
    w.say(
        "shop",
        &[http("target_opening", ago(2000)), http("target_skipped", ago(1900))],
    );
    assert_eq!(w.after(&project, &first).await.word, STOPPED);
    let broken = world_in(&[("shop", json!("{ broken"))], "state");
    broken.say(
        "shop",
        &[
            opening(ago(3000), "web1"),
            said("target_skipped", "web1", ago(2900), "secret not found"),
        ],
    );
    assert_eq!(broken.view("shop").await.word, OPENING);
}

#[tokio::test]
async fn the_ports_of_the_owner_open_last() {
    let shop = json!({"portforwards": {"ssh": [{"name": "admin-ui", "to": "web7.example.com:8080", "host": "bastion7", "localPort": 18080}]}, "http": [api()]});
    let w = world_in(&[("shop", shop)], "state");
    let port = |event: &str, ts: String| json!({"ts": ts, "event": event, "kind": "fwd", "target": "admin-ui"});
    w.say("shop", &[port("target_opening", ago(2000))]);
    let project = w.project("shop");
    let first = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!(first.word, OPENING);
    w.say("shop", &[port("target_skipped", ago(1900))]);
    assert_eq!(w.after(&project, &first).await.word, STOPPED);
    w.say(
        "shop",
        &[
            port("target_opening", ago(900)),
            port("target_up", ago(800)),
            ready(ago(700)),
        ],
    );
    w.session(
        Some("shop"),
        &with(
            live(json!([])),
            json!({"selected": [], "forwards": [{"name": "admin-ui", "state": "up"}]}),
        ),
    );
    let running = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!(
        (running.word, running.targets.len(), running.more_targets),
        (NO_REQUESTS, 0, 0)
    );
}

#[tokio::test]
async fn a_target_through_a_cluster_makes_no_start_wait() {
    let shop = json!({
        "kubernetes": [{"name": "k8s-dev", "kubeconfig": "~/k8s-dev.yaml", "proxyPort": 18001, "allow": ["get ..."]}],
        "portforwards": {"kubernetes": [{"name": "orders-way", "target": "k8s-dev", "to": "orders.shop.svc:5432"}]},
        "postgres": [{"name": "orders", "portforward": "orders-way", "database": "orders", "user": "agent_ro", "passwordEnv": "PG_PASS", "allow": ["select 1"]}],
    });
    let w = world_in(&[("shop", shop)], "state");
    let project = w.project("shop");
    let targets: Vec<_> = project
        .targets
        .iter()
        .map(|t| (t.name.as_deref().unwrap(), t.tunnel, t.item.forward.as_deref()))
        .collect();
    assert_eq!(
        targets,
        [("k8s-dev", false, None), ("orders", false, Some("orders-way"))]
    );
    let cluster =
        |event: &str, ts: String| json!({"ts": ts, "event": event, "kind": "kubernetes", "target": "k8s-dev"});
    w.say(
        "shop",
        &[
            cluster("target_opening", ago(2000)),
            cluster("target_skipped", ago(1900)),
        ],
    );
    assert_eq!(w.view_of(&project, ViewOptions::default()).await.word, STOPPED);
}

#[tokio::test]
async fn a_start_killed_while_it_opened_does_not_keep_a_later_failed_start_opening() {
    let w = world_in(&[("shop", json!({"ssh": [web1(), db1()]}))], "state");
    w.say(
        "shop",
        &[
            opening(ago(9000), "web1"),
            opening(ago(3000), "db1"),
            said("target_skipped", "db1", ago(2900), "secret not found"),
        ],
    );
    let project = w.project("shop");
    let first = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!(first.word, STOPPED);
    w.say(
        "shop",
        &[
            opening(ago(2000), "web1"),
            line("target_up", "web1", ago(1900)),
            opening(ago(1000), "web1"),
            said("target_skipped", "web1", ago(900), "port 2222 is also used"),
        ],
    );
    assert_eq!(w.after(&project, &first).await.word, STOPPED);
}

#[tokio::test]
async fn the_pid_of_a_killed_session_is_not_the_pid_of_the_next_start() {
    let w = world();
    let dead = dead_pid();
    w.say(
        "shop",
        &[
            with(ready(ago(9000)), json!({"pid": dead})),
            opening(ago(3000), "web1"),
            closing(ago(2000)),
        ],
    );
    assert_eq!(w.view("shop").await.word, CLOSING);
    let other = world();
    other.say(
        "shop",
        &[
            with(ready(ago(9000)), json!({"pid": dead})),
            line("target_reconnect", "web1", ago(3100)),
            opening(ago(3000), "web1"),
            closing(ago(2000)),
        ],
    );
    assert_eq!(other.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn closing_without_a_session_file_is_stopped_once_the_process_of_its_ready_is_gone() {
    let w = world();
    w.say(
        "shop",
        &[
            with(ready(ago(9000)), json!({"pid": dead_pid()})),
            call(ago(8000)),
            closing(ago(7000)),
        ],
    );
    let project = w.project("shop");
    let gone = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!((gone.word, gone.calls), (STOPPED, 1));
    // A pid that is no number is no process either, and neither is one that is not there.
    for pid in [json!("web1"), Value::Null] {
        let odd = world();
        let mut start = with(ready(ago(9000)), json!({"pid": pid}));
        if pid.is_null() {
            start.as_object_mut().unwrap().shift_remove("pid");
        }
        odd.say("shop", &[start, closing(ago(7000))]);
        assert_eq!(odd.view("shop").await.word, STOPPED, "{pid}");
    }
    // A pid of null, as after no session_start, is closing until CLOSED.
    let null = world();
    null.say(
        "shop",
        &[with(ready(ago(9000)), json!({"pid": null})), closing(ago(7000))],
    );
    assert_eq!(null.view("shop").await.word, CLOSING);
    w.say(
        "shop",
        &[closed(ago(6000)), opening(ago(3000), "web1"), closing(ago(2000))],
    );
    assert_eq!(w.after(&project, &gone).await.word, CLOSING);
    w.say("shop", &[closed(ago(1000))]);
    assert_eq!(w.view_of(&project, ViewOptions::default()).await.word, STOPPED);
}

#[tokio::test]
async fn a_project_that_starts_elsewhere_while_the_page_is_open() {
    let w = world();
    let project = w.project("shop");
    w.say(
        "shop",
        &[ready(ago(9000)), call(ago(8500)), closing(ago(8000)), closed(ago(7000))],
    );
    let first = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!((first.word, first.calls), (STOPPED, 1));
    w.say("shop", &[opening(ago(3000), "web1")]);
    let second = w.after(&project, &first).await;
    assert_eq!(second.word, OPENING);
    w.say("shop", &[line("target_up", "web1", ago(2500)), ready(ago(2000))]);
    w.session(Some("shop"), &live(json!([record("web1")])));
    let _server = server(&w.socket("shop"), true);
    let third = w.after(&project, &second).await;
    assert_eq!((third.word, third.calls), (ELSEWHERE, 0));
    assert_eq!(states(&third), [("web1", "up")]);
    let at = ago(10);
    w.say(
        "shop",
        &[call(at.clone()), said("target_down", "web1", ago(5), "connection lost")],
    );
    let fourth = w.after(&project, &third).await;
    assert_eq!((fourth.calls, fourth.last_call.clone()), (1, Some(at)));
    assert_eq!(states(&fourth), [("web1", "down")]);
    // The same last view twice: the lines are not counted twice.
    let again = w.after(&project, &third).await;
    assert_eq!(shown(&again), shown(&fourth));
}

#[tokio::test]
async fn the_state_of_a_target_is_the_session_file_then_the_lines_after_the_last_session_start() {
    let w = world_in(&[("shop", json!({"ssh": [web1(), db1(), app1()]}))], "state");
    w.say(
        "shop",
        &[
            ready(ago(9000)),
            said("target_down", "app1", ago(8900), "connection lost"),
            closing(ago(8800)),
            closed(ago(8700)),
            said("target_skipped", "app1", ago(8000), "port 5432 is also used"),
            line("target_up", "web1", ago(7900)),
            ready(ago(7000)),
            said(
                "target_down",
                "web1",
                ago(6000),
                "ssh: Could not resolve hostname bastion1",
            ),
            said("target_down", "db1", ago(5000), "connection lost"),
            said("target_recovered", "db1", ago(4000), "connection is back"),
            said("target_down", "other1", ago(3000), "connection lost"),
            json!({"ts": ago(3000), "event": "target_down", "target": "web1"}),
            json!({"ts": ago(3000), "event": "target_down", "kind": "ssh", "target": 5}),
            json!({"ts": ago(2000), "event": "target_up", "kind": "kube", "target": "web1"}),
        ],
    );
    let targets = json!([record("web1"), record("db1"), with(record("app1"), json!({"state": "down", "reason": "port 18001 is already in use"})),
        {"kind": "kubernetes", "name": "kube1", "state": "auth"}, {"kind": "ssh", "name": "mid1", "state": "connecting"}]);
    let selected =
        json!([{"kind": "ssh", "name": "web1"}, {"kind": "ssh", "name": "gone1"}, {"kind": "ssh", "name": "db1"}]);
    w.session(Some("shop"), &with(live(targets), json!({"selected": selected})));
    let view = w.view("shop").await;
    assert_eq!(
        states(&view),
        [
            ("web1", "down"),
            ("gone1", "skipped"),
            ("db1", "up"),
            ("app1", "down"),
            ("kube1", "down"),
            ("mid1", "connecting")
        ]
    );
    assert_eq!(view.targets[4].kind, "kubernetes");
}

#[tokio::test]
async fn a_target_that_went_down_an_hour_ago_in_an_older_log_file() {
    let w = world_in(&[("shop", json!({"ssh": [web1(), db1()]}))], "state");
    let hour = 3_600_000;
    let mut older = vec![
        ready(ago(hour + 1000)),
        said("target_down", "web1", ago(hour), "connection lost"),
    ];
    older.extend((0..2100).map(|i| call(ago(hour - i * 1000))));
    w.append(&w.older_log("shop", "20261215-080000"), &[call(ago(2 * hour))]);
    w.append(&w.older_log("shop", "20261215-090000"), &older);
    let last = ago(10);
    let mut current: Vec<Value> = (0..500).map(|i| call(ago(1000 - i))).collect();
    current.push(call(last.clone()));
    w.say("shop", &current);
    w.session(Some("shop"), &live(json!([record("web1"), record("db1")])));
    let view = w.view("shop").await;
    assert_eq!(states(&view), [("web1", "down"), ("db1", "up")]);
    assert_eq!((view.calls, view.last_call.clone()), (2601, Some(last)));
}

#[tokio::test]
async fn after_a_target_reconnect_the_session_file_counts_again_once_it_is_newer() {
    let w = world_in(&[("shop", json!({"ssh": [web1(), db1(), app1()]}))], "state");
    let at = time::now_ms() - 60000;
    let iso = time::iso_string;
    w.say(
        "shop",
        &[
            ready(ago(120_000)),
            said("target_down", "web1", ago(100_000), "connection lost"),
            said(
                "target_reconnect",
                "web1",
                iso(at),
                "the owner asked to connect this target again",
            ),
            line("target_opening", "web1", iso(at + 100)),
            said("target_warn", "web1", iso(at + 200), "a warning"),
            line("target_reconnect", "db1", iso(at)),
            line("target_up", "db1", iso(at + 300)),
            line("target_reconnect", "app1", iso(at)),
            said(
                "target_skipped",
                "app1",
                iso(at + 400),
                "the reconnect failed inside start",
            ),
        ],
    );
    let selected =
        json!([{"kind": "ssh", "name": "web1"}, {"kind": "ssh", "name": "db1"}, {"kind": "ssh", "name": "app1"}]);
    let file = w.session(
        Some("shop"),
        &with(
            live(json!([record("web1"), record("db1")])),
            json!({"selected": selected}),
        ),
    );
    let touched = |ms: i64| {
        let time = std::time::UNIX_EPOCH + Duration::from_millis(ms as u64);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    };
    touched(at - 10000);
    assert_eq!(
        states(&w.view("shop").await),
        [("web1", "connecting"), ("db1", "up"), ("app1", "skipped")]
    );
    touched(at + 10000);
    let newer = w.view("shop").await;
    assert_eq!(states(&newer), [("web1", "up"), ("db1", "up"), ("app1", "skipped")]);
    w.say("shop", &[said("target_down", "web1", ago(10), "connection lost")]);
    let after = w.after(&w.project("shop"), &newer).await;
    assert_eq!(states(&after), [("web1", "down"), ("db1", "up"), ("app1", "skipped")]);
}

#[tokio::test]
async fn calls_are_counted_from_the_last_session_start_once_each() {
    let w = world();
    let at = ago(100);
    w.say(
        "shop",
        &[
            ready(ago(9000)),
            call(ago(8000)),
            call(ago(7000)),
            ready(ago(6000)),
            with(call(ago(5000)), json!({"event": "call_start", "callId": "c1"})),
            with(call(ago(4000)), json!({"callId": "c1"})),
            json!({"ts": ago(3000), "event": "list"}),
            with(call(ago(2000)), json!({"event": "call", "decision": "refused"})),
            with(call(at.clone()), json!({"ts": 5})),
            with(call(ago(50)), json!({"event": "call_start", "callId": "c2"})),
        ],
    );
    let view = w.view("shop").await;
    assert_eq!((view.calls, view.last_call.clone()), (3, None));
    w.say("shop", &[call(at.clone())]);
    let after = w.view("shop").await;
    assert_eq!((after.calls, after.last_call.clone()), (4, Some(at)));
}

#[tokio::test]
async fn a_log_renamed_cut_short_or_taken_away_is_read_again_from_its_start() {
    let w = world();
    let log = w.log("shop");
    let project = || w.project("shop");
    let none = w.view("shop").await;
    let still = w.after(&project(), &none).await;
    assert_eq!(still.calls, 0);
    w.say("shop", &[ready(ago(9000)), call(ago(8000))]);
    let first = w.after(&project(), &still).await;
    assert_eq!(first.calls, 1);
    std::fs::rename(&log, w.older_log("shop", "20261215-090000")).unwrap();
    w.say("shop", &[call(ago(7000))]);
    let second = w.after(&project(), &first).await;
    assert_eq!(second.calls, 2);
    std::fs::write(&log, "").unwrap();
    let third = w.after(&project(), &second).await;
    assert_eq!(third.calls, 1);
    std::fs::remove_file(&log).unwrap();
    std::fs::remove_file(w.older_log("shop", "20261215-090000")).unwrap();
    std::fs::create_dir(w.older_log("shop", "20261215-100000")).unwrap();
    let fourth = w.after(&project(), &third).await;
    assert_eq!((fourth.calls, fourth.word), (0, STOPPED));
    let name = std::ffi::CString::new(log).unwrap();
    // SAFETY: the pointer is a C string that lives until the call returns.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert_eq!(w.view("shop").await.calls, 0);
}

#[tokio::test]
async fn a_session_file_with_wrong_types_wrong_names_and_10000_targets() {
    let w = world();
    let many: Vec<Value> = (0..10000).map(|i| record(&format!("t{i}"))).collect();
    let mut targets = vec![
        Value::Null,
        json!(5),
        json!("web1"),
        json!([]),
        json!({"kind": "nope", "name": "web1"}),
        json!({"kind": "ssh", "name": "Not A Name"}),
        json!({"kind": "ssh", "name": 42}),
        json!({"kind": "ssh", "name": "web1", "state": 7, "allow": "everything", "reason": 9}),
        record("web1"),
    ];
    targets.extend(many.clone());
    w.session(
        Some("shop"),
        &with(
            live(json!(targets)),
            json!({"selected": "everything", "startedAt": 12345}),
        ),
    );
    let project = w.project("shop");
    let view = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!((view.word, view.started_at.clone()), (NO_REQUESTS, None));
    assert_eq!(
        (view.targets.len(), view.more_targets),
        (MAX_TARGETS, 10002 - MAX_TARGETS)
    );
    assert_eq!(
        view.targets[..2],
        [target_view("web1", "down", true), target_view("web1", "up", false)]
    );
    assert_eq!(view.targets[2].name, "t0");
    let again = w.after(&project, &view).await;
    assert_eq!(shown(&again), shown(&view));
    let selected: Vec<Value> = many
        .iter()
        .rev()
        .map(|r| json!({"kind": r["kind"], "name": r["name"]}))
        .collect();
    w.session(Some("shop"), &with(live(json!(many)), json!({"selected": selected})));
    let ordered = w.after(&project, &again).await;
    assert_eq!(
        (ordered.targets[0].name.as_str(), ordered.more_targets),
        ("t9999", 10000 - MAX_TARGETS)
    );
    for text in [
        "[1]".to_string(),
        "5".into(),
        "{not json".into(),
        format!("{{\"pid\":{},\"x\":\"{}\"}}", me(), " ".repeat(4 * 1024 * 1024)),
        format!("{{\"pid\":\"{}\"}}", me()),
    ] {
        w.session(Some("shop"), &json!(text));
        let seen = w.view_of(&project, ViewOptions::default()).await;
        assert_eq!((seen.word, seen.targets.len()), (STOPPED, 0));
    }
    let file = format!("{}/session.json", paths::session_dir(&w.own(Some("shop"))).unwrap());
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!(w.view_of(&project, ViewOptions::default()).await.word, STOPPED);
}

// JSON.parse of Node reads any depth; js::parse stops at 128 levels (DIFFERENCES.md).
#[tokio::test]
async fn deep_values() {
    let w = world_in(&[("shop", json!({"ssh": [web1(), db1()]}))], "state");
    let deep = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));
    let web = js::stringify(&record("web1")).replace("[\"uptime\"]", &deep(100));
    let db = js::stringify(&with(record("db1"), json!({"block": ["rm *"]})));
    let text = format!(
        "{{\"pid\":{},\"startedAt\":{},\"targets\":[{web},{db}]}}",
        me(),
        deep(100)
    );
    w.session(Some("shop"), &json!(text));
    let reconnect = |name: &str| {
        format!(
            "{{\"ts\":{},\"event\":\"target_reconnect\",\"kind\":\"ssh\",\"target\":\"{name}\"}}\n",
            deep(100)
        )
    };
    w.say(
        "shop",
        &[
            ready(ago(60000)),
            json!(reconnect("web1")),
            json!(reconnect("db1")),
            line("target_up", "db1", ago(10)),
        ],
    );
    let view = w.view("shop").await;
    assert_eq!(view.started_at, None);
    assert_eq!(
        view.targets,
        [target_view("web1", "connecting", true), target_view("db1", "up", false)]
    );
    // A session file nested further than js::parse reads is no session.
    let other = world();
    other.session(
        Some("shop"),
        &json!(format!("{{\"pid\":{},\"x\":{}}}", me(), deep(200))),
    );
    assert_eq!(other.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn a_session_with_other_rules_than_the_file_has() {
    let w = world_in(
        &[
            ("shop", json!({"ssh": [web1(), db1(), app1()]})),
            ("billing", json!("{ broken")),
        ],
        "state",
    );
    let targets = json!([
        with(record("web1"), json!({"allow": ["uptime", "df"]})),
        with(record("db1"), json!({"block": ["rm *"]})),
        record("app1"),
        record("gone1")
    ]);
    let named = |names: &[&str]| {
        json!(
            names
                .iter()
                .map(|n| json!({"kind": "ssh", "name": n}))
                .collect::<Vec<_>>()
        )
    };
    w.session(
        Some("shop"),
        &with(
            live(targets),
            json!({"selected": named(&["web1", "db1", "app1", "new1", "gone1"])}),
        ),
    );
    let view = w.view("shop").await;
    assert_eq!(
        rules(&view),
        [
            ("web1", true),
            ("db1", false),
            ("app1", false),
            ("new1", false),
            ("gone1", true)
        ]
    );
    w.write_inventory(Some("shop"), &json!({"ssh": [web1(), with(db1(), json!({"block": ["rm -rf *"]})), with(app1(), json!({"block": ["reboot"]}))]}));
    let changed = w.view("shop").await;
    assert_eq!(
        rules(&changed),
        [
            ("web1", true),
            ("db1", true),
            ("app1", true),
            ("new1", false),
            ("gone1", true)
        ]
    );
    w.session(
        Some("billing"),
        &with(
            live(json!([record("web1")])),
            json!({"selected": named(&["web1", "new1"])}),
        ),
    );
    assert_eq!(rules(&w.view("billing").await), [("web1", true), ("new1", false)]);
}

#[tokio::test]
async fn a_log_file_seen_under_two_names_is_read_once() {
    let w = world();
    w.say("shop", &[call(ago(30)), call(ago(20))]);
    std::fs::hard_link(w.log("shop"), w.older_log("shop", "20261215-090000")).unwrap();
    assert_eq!(w.view("shop").await.calls, 2);
}

#[tokio::test]
async fn only_the_last_part_of_a_large_log_file_is_read() {
    let w = world();
    let mut older = vec![ready(ago(9000))];
    older.extend((1..=3).map(|_| call(ago(8000))));
    w.append(&w.older_log("shop", "20261215-090000"), &older);
    let filler = json!(format!("{}\n", "x".repeat(1024 * 1024 - 1)));
    let fill = vec![filler; 8];
    let mut current = vec![ready(ago(7000)), call(ago(6500))];
    current.extend(fill.clone());
    current.extend([call(ago(5000)), call(ago(4000))]);
    w.say("shop", &current);
    let project = w.project("shop");
    let first = w.view_of(&project, ViewOptions::default()).await;
    assert_eq!((first.calls, first.word), (2, STOPPED));
    let mut more = vec![call(ago(3500))];
    more.extend(fill);
    more.push(call(ago(3000)));
    w.say("shop", &more);
    assert_eq!(w.after(&project, &first).await.calls, 3);
}

#[tokio::test]
async fn no_function_starts_a_program() {
    let shop = json!({"ssh": [web1()]});
    let w = world_in(
        &[("shop", shop.clone()), ("billing", json!("{ broken")), ("ops", shop)],
        "state",
    );
    w.say("shop", &[ready(ago(60000)), call(ago(100))]);
    w.session(
        Some("shop"),
        &with(
            live(json!([record("web1")])),
            json!({"processStartedAt": time::now_ms() - 60000}),
        ),
    );
    w.session(
        Some("billing"),
        &with(live(json!([record("web1")])), json!({"pid": dead_pid()})),
    );
    w.say("ops", &[opening(ago(1000), "web1")]);
    let _server = server(&w.socket("shop"), true);
    let projects = w.projects();
    let mut words = Vec::new();
    for project in &projects.projects {
        words.push(w.view_of(project, ViewOptions::default()).await.word);
    }
    let here = ViewOptions {
        here: [Some("billing".to_string())].into(),
        ..ViewOptions::default()
    };
    words.push(w.view_of(&projects.projects[0], here).await.word);
    assert_eq!(words, [STOPPED, OPENING, ELSEWHERE, HERE]);
    // What would run ps or another program is not named in these two files.
    for source in [include_str!("data.rs"), include_str!("read.rs")] {
        for word in [
            "exec::",
            "Command::",
            "process_start_time",
            "command_line",
            "born_of",
            "is_live",
            "live_session(",
        ] {
            assert!(!source.contains(word), "{word}");
        }
    }
}

#[tokio::test]
async fn with_ask_once_the_control_socket_is_asked_again_only_when_the_session_file_changed() {
    let w = world();
    w.say("shop", &[ready(ago(60000))]);
    w.session(Some("shop"), &live(json!([record("web1")])));
    let (connections, _) = server(&w.socket("shop"), true);
    let once = |last| ViewOptions {
        ask_once: true,
        last,
        ..ViewOptions::default()
    };
    let project = w.project("shop");
    let first = w.view_of(&project, once(None)).await;
    let second = w.view_of(&project, once(Some(&first))).await;
    let third = w.view_of(&project, once(Some(&second))).await;
    assert_eq!([first.word, second.word, third.word], [ELSEWHERE; 3]);
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    w.after(&project, &third).await;
    assert_eq!(connections.load(Ordering::SeqCst), 2);
    w.session(
        Some("shop"),
        &with(live(json!([record("web1")])), json!({"startedAt": ago(1)})),
    );
    let fourth = w.view_of(&project, once(Some(&third))).await;
    w.view_of(&project, once(Some(&fourth))).await;
    assert_eq!(connections.load(Ordering::SeqCst), 3);
}

#[test]
fn the_inventory_of_a_project_and_the_states_of_the_lines() {
    let w = world_in(
        &[("shop", json!({"ssh": [web1()]})), ("broken", json!("{ not json"))],
        "state",
    );
    let inventory = w
        .project("shop")
        .inventory()
        .map(|i| i.targets()["ssh"][0]["name"].clone());
    assert_eq!(inventory, Some(json!("web1")));
    assert!(w.project("broken").inventory().is_none());
    assert_eq!(line_state("target_reconnect"), Some("connecting"));
    assert_eq!(line_state("target_warn"), None);
}

#[tokio::test]
async fn with_a_tally_of_the_caller_no_log_is_read_and_session_targets_reads_the_session_file_alone() {
    let w = world();
    w.session(Some("shop"), &live(json!([record("web1")])));
    w.say("shop", &[]);
    let mut tally = Tally::default();
    for entry in [ready(ago(60000)), call(ago(100)), closing(ago(500)), closed(ago(400))] {
        feed(&mut tally, entry.as_object().unwrap());
    }
    let project = w.project("shop");
    let view = w
        .view_of(
            &project,
            ViewOptions {
                tally: Some(&tally),
                ..ViewOptions::default()
            },
        )
        .await;
    assert_eq!((view.word, view.calls), (STOPPED, 1));
    // After a view with a tally the log is read from its start.
    assert_eq!(w.after(&project, &view).await.calls, 0);
    let targets = || session_targets(&kinds(), &w.env, &project);
    assert_eq!(targets(), [target_view("web1", "up", false)]);
    w.session(
        Some("shop"),
        &with(live(json!([record("web1")])), json!({"pid": dead_pid()})),
    );
    assert!(targets().is_empty());
    std::fs::remove_file(format!(
        "{}/session.json",
        paths::session_dir(&w.own(Some("shop"))).unwrap()
    ))
    .unwrap();
    assert!(targets().is_empty());
}

// test/inventory-targets.test.js: the projects as the web page reads them.
#[test]
fn a_file_in_the_new_form_reads_as_one_in_the_older_form() {
    let app = json!({"name": "app1", "host": "192.0.2.11", "allow": ["uptime"]});
    let redis = json!([{"name": "cache", "host": "192.0.2.22", "tunnel": {"host": "bastion1"}}]);
    let w = world_in(
        &[
            ("older", json!({"ssh": [web1()], "redis": redis})),
            ("newer", json!({"targets": {"ssh": [web1()], "redis": redis}})),
            ("bad-older", json!({"ssh": [web1(), 5], "redis": redis, "shh": []})),
            (
                "bad-newer",
                json!({"targets": {"ssh": [web1(), 5], "redis": redis, "shh": []}}),
            ),
            (
                "mixed",
                json!({"ssh": [web1(), 5], "targets": {"redis": redis, "ssh": [app, null]}}),
            ),
        ],
        "state",
    );
    let valid = |name: &str| {
        let project = w.project(name);
        assert_eq!(project.error, None);
        project
            .targets
            .iter()
            .map(|t| {
                (
                    t.name.clone().unwrap(),
                    t.tunnel,
                    t.item.target.clone().map(Value::Object),
                )
            })
            .collect::<Vec<_>>()
    };
    let older = valid("older");
    assert_eq!(older, valid("newer"));
    assert_eq!(
        older.iter().map(|(n, t, _)| (n.as_str(), *t)).collect::<Vec<_>>(),
        [("web1", false), ("cache", true)]
    );
    let raws = |name: &str| {
        let project = w.project(name);
        project
            .targets
            .iter()
            .map(|t| (t.item.kind.clone(), Value::Object(t.item.raw.clone().unwrap())))
            .collect::<Vec<_>>()
    };
    let item = |kind: &str, raw: &Value| (kind.to_string(), raw.clone());
    assert_eq!(
        w.project("bad-older").error.as_deref(),
        Some("inventory: unknown key \"shh\"")
    );
    assert_eq!(
        w.project("bad-newer").error.as_deref(),
        Some("inventory: targets: unknown key \"shh\"")
    );
    assert_eq!(raws("bad-older"), [item("ssh", &web1()), item("redis", &redis[0])]);
    assert_eq!(raws("bad-newer"), raws("bad-older"));
    assert_eq!(
        raws("mixed"),
        [item("ssh", &web1()), item("ssh", &app), item("redis", &redis[0])]
    );
}

#[test]
fn a_file_with_a_key_twice_is_refused_and_shows_what_is_left() {
    let w = world_in(&[], "state");
    let list = |names: &[&str]| {
        json!(
            names
                .iter()
                .map(|n| json!({"name": n, "host": format!("{n}.example.com")}))
                .collect::<Vec<_>>()
        )
    };
    let read = |text: String| {
        w.write_inventory(Some("ops"), &json!(text));
        let project = w.project("ops");
        let names: Vec<String> = project
            .targets
            .iter()
            .map(|t| format!("{} {}", t.item.kind, t.name.clone().unwrap()))
            .collect();
        (project.error.clone().unwrap(), names)
    };
    let (two, one) = (js::stringify(&list(&["web1", "web2"])), js::stringify(&list(&["web3"])));
    let (error, names) = read(format!(
        "{{\"targets\": {{\"ssh\": {two}}},\n\"targets\": {{\"ssh\": {one}}}}}"
    ));
    assert!(error.contains("\"targets\""), "{error}");
    assert_eq!(names, ["ssh web3"]);
    let (error, names) = read(format!("{{\"ssh\": {two},\n\"ssh\": {one}}}"));
    assert!(error.contains("\"ssh\""), "{error}");
    assert_eq!(names, ["ssh web3"]);
    // Only the places of the two forms hold targets for the page.
    let mixed =
        json!({"target": {"ssh": list(&["web1"])}, "targets": {"ssh": list(&["web2"])}, "ssh": list(&["web3"])});
    let (error, names) = read(js::stringify(&mixed));
    assert_eq!(error, "inventory: unknown key \"target\"");
    assert_eq!(names, ["ssh web3", "ssh web2"]);
    let (_, names) = read(js::stringify(&json!({"target": {"ssh": list(&["web1"])}})));
    assert!(names.is_empty());
}

// A log renamed away before the next line was written: the older files are all there is, and each is read.
#[tokio::test]
async fn without_a_current_log_the_older_ones_are_read() {
    let w = world();
    w.append(
        &w.older_log("shop", "20261214-090000"),
        &[ready(ago(9000)), call(ago(8000))],
    );
    w.append(&w.older_log("shop", "20261215-090000"), &[call(ago(7000))]);
    assert_eq!(w.view("shop").await.calls, 2);
}

#[tokio::test]
async fn the_log_is_read_back_to_the_session_start_also_over_a_file_of_other_lines() {
    let w = world();
    w.append(
        &w.older_log("shop", "20261215-090000"),
        &[ready(ago(9000)), call(ago(8000))],
    );
    w.say("shop", &[line("target_up", "web1", ago(7500)), call(ago(7000))]);
    assert_eq!(w.view("shop").await.calls, 2);
}

// The part that is read starts inside a line; what is left of that line is dropped, though it reads as an entry.
#[tokio::test]
async fn the_cut_off_first_line_of_the_part_read_is_no_entry() {
    let w = world();
    let left = format!("{}\n", js::stringify(&call(ago(8000))));
    let after = [call(ago(6000))];
    let after: String = after
        .iter()
        .map(|entry| format!("{}\n", js::stringify(entry)))
        .collect();
    let most = usize::try_from(MAX_READ_BYTES).unwrap();
    let filler = format!("{}\n", "x".repeat(most - 1 - left.len() - after.len() - 1));
    // The last MAX_READ_BYTES start one byte before the "{" of `left`.
    w.say("shop", &[json!(format!("yy{left}{after}{filler}"))]);
    assert_eq!(w.view("shop").await.calls, 1);
}

#[tokio::test]
async fn a_start_is_opening_only_while_a_target_of_its_last_attempt_may_still_open() {
    let w = world();
    w.say(
        "shop",
        &[
            opening(ago(900), "web1"),
            line("target_skipped", "web1", ago(800)),
            opening(ago(700), "db1"),
            opening(ago(600), "app1"),
            line("target_skipped", "app1", ago(500)),
        ],
    );
    assert_eq!(w.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn a_port_of_the_owner_among_the_attempts_ends_the_wait_for_a_tunnel() {
    let through = with(db1(), json!({"tunnel": {"host": "bastion1", "localPort": 16000}}));
    let w = world_in(
        &[("shop", json!({"ssh": [web1()], "http": [with(api(), through)]}))],
        "state",
    );
    let port = |event: &str, ts: String| json!({"ts": ts, "event": event, "kind": "fwd", "target": "admin-ui"});
    w.say(
        "shop",
        &[
            opening(ago(900), "web1"),
            line("target_skipped", "web1", ago(800)),
            port("target_opening", ago(700)),
            port("target_skipped", ago(600)),
        ],
    );
    assert_eq!(w.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn closing_after_a_ready_without_a_pid_is_stopped() {
    let w = world();
    let ready = json!({"ts": ago(900), "event": "session_start", "targets": [], "message": "0 targets"});
    w.say("shop", &[ready, closing(ago(800))]);
    assert_eq!(w.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn a_session_file_of_a_process_that_is_gone_is_stopped_whatever_the_log_says() {
    let w = world();
    w.say("shop", &[opening(ago(900), "web1")]);
    w.session(
        Some("shop"),
        &with(live(json!([record("web1")])), json!({"pid": dead_pid()})),
    );
    assert_eq!(w.view("shop").await.word, STOPPED);
}

#[tokio::test]
async fn what_the_control_socket_answered_is_forgotten_with_its_session_file() {
    let w = world();
    w.say("shop", &[ready(ago(60000))]);
    let file = w.session(Some("shop"), &live(json!([record("web1")])));
    let socket = w.socket("shop");
    server(&socket, true);
    let once = |last| ViewOptions {
        ask_once: true,
        last,
        ..ViewOptions::default()
    };
    let project = w.project("shop");
    let first = w.view_of(&project, once(None)).await;
    assert_eq!(first.word, ELSEWHERE);
    std::fs::remove_file(&file).unwrap();
    std::fs::remove_file(&socket).unwrap();
    let second = w.view_of(&project, once(Some(&first))).await;
    w.session(Some("shop"), &live(json!([record("web1")])));
    assert_eq!(w.view_of(&project, once(Some(&second))).await.word, NO_REQUESTS);
}

#[test]
fn a_session_file_without_a_pid_has_no_targets() {
    let w = world();
    let mut session = live(json!([record("web1")]));
    session.as_object_mut().unwrap().shift_remove("pid");
    w.session(Some("shop"), &session);
    assert!(session_targets(&kinds(), &w.env, &w.project("shop")).is_empty());
}

#[tokio::test]
async fn a_file_as_old_as_the_reconnect_does_not_count_yet() {
    let w = world();
    let at = time::now_ms() - 60000;
    w.say(
        "shop",
        &[
            ready(ago(120_000)),
            said("target_reconnect", "web1", time::iso_string(at), "asked"),
        ],
    );
    let file = w.session(Some("shop"), &live(json!([record("web1")])));
    let when = std::time::UNIX_EPOCH + Duration::from_millis(u64::try_from(at).unwrap());
    let open = std::fs::File::options().write(true).open(file).unwrap();
    open.set_modified(when).unwrap();
    assert_eq!(states(&w.view("shop").await), [("web1", "connecting")]);
}

#[tokio::test]
async fn a_record_without_a_kind_is_not_shown_and_a_block_that_is_no_list_is_none() {
    let w = world();
    let unnamed = json!({"name": "db1", "allow": ["uptime"], "state": "up"});
    let odd = with(record("web1"), json!({"block": "x"}));
    w.session(Some("shop"), &live(json!([unnamed, odd])));
    let view = w.view("shop").await;
    assert_eq!(rules(&view), [("web1", false)]);
}

#[test]
fn a_broken_inventory_shows_at_most_max_targets_of_all_its_kinds() {
    let entries = |kind: &str| -> Vec<Value> {
        (0..600)
            .map(|i| json!({"name": format!("{kind}{i}"), "host": 1}))
            .collect()
    };
    let w = world_in(
        &[("shop", json!({"ssh": entries("web"), "http": entries("api")}))],
        "state",
    );
    let project = w.project("shop");
    assert!(project.error.is_some());
    assert_eq!(project.targets.len(), MAX_TARGETS);
}

fn own_of(label: &str) -> Option<Own> {
    Some(Own {
        label: label.into(),
        base: "command".into(),
    })
}

// An inventory with a target of an own kind. With `broken`, a file that is not valid: web1 has no host.
fn own_world(broken: bool) -> World {
    let mut web = json!({"name": "web1", "allow": ["uptime"]});
    if !broken {
        web["host"] = "web1.example.com".into();
    }
    let shop = json!({"name": "shop-eu", "allow": ["orders list"], "env": {"T": {"fromEnv": "T_EU"}}});
    world_in(
        &[(
            "default",
            json!({"kinds": {"shop": {"program": "shopctl"}}, "targets": {"shop": [shop], "ssh": [web]}}),
        )],
        "state",
    )
}

#[test]
fn a_file_with_own_kinds_that_the_page_cannot_validate_still_shows_their_targets() {
    let w = own_world(true);
    let found = read_projects(&kinds(), &w.env, None);
    let project = &found.projects[0];
    assert!(project.error.is_some());
    let items: Vec<_> = project
        .targets
        .iter()
        .map(|t| (t.item.kind.as_str(), t.own.clone(), t.name.as_deref()))
        .collect();
    assert_eq!(
        items,
        [("ssh", None, Some("web1")), ("shop", own_of("shop"), Some("shop-eu"))]
    );
    // The fields are those of command.
    assert_eq!(project.targets[1].item.base.as_deref(), Some("command"));
}

#[test]
fn a_valid_file_with_own_kinds_shows_their_targets_with_label_base_and_fields() {
    let w = own_world(false);
    let found = read_projects(&kinds(), &w.env, None);
    let project = &found.projects[0];
    assert_eq!(project.error, None);
    let own = project.targets.iter().find(|t| t.item.kind == "shop").unwrap();
    assert_eq!(
        (own.own.clone(), own.name.as_deref()),
        (own_of("shop"), Some("shop-eu"))
    );
    let fields: Vec<_> = crate::fields::fields_of(&own.item)
        .into_iter()
        .map(|row| (row.name, row.value))
        .collect();
    assert_eq!(fields, [("env.T".to_string(), "T_EU".to_string())]);
    let written = own.written().map(|written| Value::Object(written.clone()));
    let tree = crate::fields::json_of(&own.item, written.as_ref());
    assert_eq!(tree["env"]["T"]["fromEnv"], "T_EU");
}

#[test]
fn a_session_shows_its_own_targets_with_the_label_of_the_session() {
    let w = own_world(false);
    let record = |kind: &str, name: &str| json!({"kind": kind, "name": name, "description": "", "allow": ["orders list"], "state": "up"});
    let dir = paths::session_dir(&w.own(None)).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let session = json!({
        "pid": me(), "startedAt": "now", "kinds": [{"name": "shop", "label": "sh"}],
        "selected": [{"kind": "shop", "name": "shop-eu"}, {"kind": "shop", "name": "shop-us"}],
        "targets": [record("shop", "shop-eu"), record("nope", "x")],
    });
    std::fs::write(js::path::join(&[&dir, SESSION_FILE]), js::stringify(&session)).unwrap();
    let found = read_projects(&kinds(), &w.env, None);
    let views = session_targets(&kinds(), &w.env, &found.projects[0]);
    let shown: Vec<_> = views
        .iter()
        .map(|t| (t.kind.as_str(), t.own.clone(), t.name.as_str(), t.state))
        .collect();
    assert_eq!(
        shown,
        [
            ("shop", own_of("sh"), "shop-eu", "up"),
            ("shop", own_of("sh"), "shop-us", "skipped")
        ]
    );
}

// The log reads the own kinds from the object it is given, as lineSubjects of Node does: without them the selection of a
// session that names an own target is thrown away.
#[test]
fn the_object_that_line_subjects_is_given_holds_the_kinds_of_the_session() {
    let own = json!([{"name": "shop", "label": "sh"}]);
    let selected = json!([{"kind": "shop", "name": "shop-eu"}]);
    let session = json!({"kinds": own, "selected": selected, "targets": [], "pid": 1});
    assert_eq!(
        Value::Object(listed(&session, Vec::new())),
        json!({"selected": selected, "kinds": own, "targets": []})
    );
    assert_eq!(Value::Object(listed(&json!({}), Vec::new())), json!({"targets": []}));
}
