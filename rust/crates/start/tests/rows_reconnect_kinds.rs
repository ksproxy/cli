//! test/reconnect-kinds.test.js: what the kinds kubernetes and mcp need at a reconnect, through start itself.

#[path = "support/agent.rs"]
mod agent;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl_rows.rs"]
mod kubectl;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::net::TcpListener;

use ksp_base::{Env, js};
use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch, plain};

// The file of a socket is there a moment before it takes a connection.
fn listens(socket: &str) -> bool {
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("a port")
        .local_addr()
        .expect("its address")
        .port()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

struct Run {
    world: World,
    env: Env,
    term: Term,
}

async fn begin(world: World, env: Env) -> Run {
    let all = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let term = launch(&env, all, plain(), |_, _| {});
    term.shows("Leave this running").await;
    let socket = world.state("s/ctl-sock");
    term.until("the control socket", |_| listens(&socket)).await;
    Run { world, env, term }
}

impl Run {
    async fn reconnect(&self, name: &str) -> (Vec<Message>, Asked) {
        let mut messages = Vec::new();
        let result = ask_control(&self.world.state("s/ctl-sock"), name, |message| {
            if !matches!(message, Message::End(_)) {
                messages.push(message);
            }
            true
        })
        .await;
        (messages, result)
    }

    fn json(&self, name: &str) -> Value {
        let text = std::fs::read_to_string(self.world.state(&format!("session/{name}"))).expect(name);
        js::parse(&text).expect("JSON")
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.world.state(&format!("session/{name}"))).expect(name)
    }

    fn session(&self) -> Value {
        self.json("session.json")
    }

    fn record(&self, name: &str) -> Value {
        let session = self.session();
        let found = session["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .find(|t| t["name"] == name);
        found.cloned().unwrap_or(Value::Null)
    }

    fn proxy(&self) -> Option<i32> {
        let text = std::fs::read_to_string(self.world.state("s/kube-lab.pid")).ok()?;
        i32::try_from(js::parse(&text).ok()?["pid"].as_i64()?).ok()
    }

    async fn stop(self) {
        assert_eq!(self.term.stop().await.0, Ok(0));
    }
}

fn line(text: &str) -> Vec<Message> {
    vec![Message::Line(text.into())]
}

fn up(name: &str) -> (Vec<Message>, Asked) {
    (line(&format!("{name} UP")), Asked::End(true))
}

fn skipped(text: String) -> (Vec<Message>, Asked) {
    (line(&text), Asked::End(false))
}

// A cluster with these fields, and the stand-in kubectl.
fn cluster(world: &World, more: Value) -> (Value, u16) {
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
    let port = free_port();
    let mut lab = json!({"name": "lab", "kubeconfig": kubeconfig, "proxyPort": port, "description": "lab cluster",
        "allow": ["get ..."]});
    lab.as_object_mut()
        .expect("an object")
        .extend(more.as_object().cloned().unwrap_or_default());
    (lab, port)
}

fn kube_world(more: Value, extra: &[(&str, &str)]) -> (World, Env, u16) {
    let scratch = World::new(&json!({}));
    let (lab, port) = cluster(&scratch, more);
    let world = World::new(&json!({"kubernetes": [lab]}));
    let mut env = env_of(&world, extra);
    kubectl::with_kubectl(&world.folder, &mut env);
    // The kubeconfig lives as long as the test.
    std::mem::forget(scratch);
    (world, env, port)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_keeps_the_proxy_port_and_the_old_proxy_is_gone() {
    for ignores in ["", "1"] {
        let (world, env, port) = kube_world(json!({}), &[("KSP_FAKE_IGNORE_TERM", ignores)]);
        let run = begin(world, env).await;
        let first = run.proxy().expect("a proxy");
        assert!(alive(first));
        let config = run.file("kubeconfig");
        assert!(
            config.contains(&format!("server: http://127.0.0.1:{port}\n")),
            "{config}"
        );
        let before = run.session();
        assert_eq!(run.record("lab")["proxyPort"], port);
        assert_eq!(run.reconnect("lab").await, up("kube lab"));
        let second = run.proxy().expect("a proxy");
        assert_ne!(first, second);
        assert!(!alive(first), "the old proxy process is gone");
        assert!(alive(second));
        assert_eq!(run.file("kubeconfig"), config);
        assert_eq!(run.session(), before, "the same record");
        run.stop().await;
        assert!(!alive(second));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_another_project_took_meanwhile_skips_the_cluster_with_the_text_of_start() {
    let (world, env, port) = kube_world(json!({}), &[]);
    let run = begin(world, env).await;
    let first = run.proxy().expect("a proxy");
    // A live session of the project ops, written now, names the same port.
    let ops = run.world.state("p/ops/session");
    ksp_base::paths::ensure_dir(&ops).expect("the folder");
    let pid = std::process::id();
    let mut session = json!({"version": 1, "pid": pid, "startedAt": "2026-12-14T10:00:00.000Z",
        "targets": [{"kind": "kubernetes", "name": "lab", "proxyPort": port}]});
    if let Some(born) = ksp_base::session::process_start_time(i32::try_from(pid).expect("a pid")) {
        session["processStartedAt"] = born.into();
    }
    std::fs::write(format!("{ops}/session.json"), js::stringify(&session)).expect("written");
    let said = run.term.err.text().len();
    let why = format!("port {port} is also used by project ops; give each project its own port");
    assert_eq!(run.reconnect("lab").await, skipped(format!("kube lab SKIPPED {why}")));
    let since = run.term.err.text()[said..].to_owned();
    assert!(
        since.ends_with(&format!("{why}\n")) && since.contains("SKIPPED"),
        "{since}"
    );
    assert!(!since.contains("failed inside start"), "{since}");
    // The old proxy was closed before the open, and no new one was started.
    assert!(!alive(first));
    assert_eq!(run.proxy(), None);
    assert_eq!(run.session()["targets"], json!([]));
    assert_eq!(
        run.session()["selected"],
        json!([{"kind": "kubernetes", "name": "lab"}])
    );
    assert!(!run.file("kubeconfig").contains("lab"));

    // The port is free again, but an inventory file of a project cannot be read now.
    std::fs::remove_file(format!("{ops}/session.json")).expect("removed");
    let projects = run.world.folder.at("c/projects");
    ksp_base::paths::ensure_dir(&projects).expect("the folder");
    let bad = format!("{projects}/shop.json");
    std::fs::write(&bad, "not json").expect("written");
    let wanted = skipped(format!("kube lab SKIPPED cannot read {bad} to check its ports"));
    assert_eq!(run.reconnect("lab").await, wanted);
    assert_eq!(run.proxy(), None);
    std::fs::remove_file(&bad).expect("removed");
    assert_eq!(run.reconnect("lab").await, up("kube lab"));
    assert_eq!(run.record("lab")["proxyPort"], port);
    assert!(
        run.file("kubeconfig")
            .contains(&format!("server: http://127.0.0.1:{port}\n"))
    );
    run.stop().await;
}

// Two folders of fileRoots: config can be used; held holds the kubeconfig of lab, a file that ksproxy protects.
struct Roots {
    world: World,
    config: String,
    held: String,
    paths: [String; 4],
}

fn roots() -> Roots {
    let world = World::new(&json!({}));
    let (config, held) = (world.folder.at("config"), world.folder.at("held"));
    std::fs::create_dir_all(&config).expect("the folder");
    std::fs::create_dir_all(&held).expect("the folder");
    let written = |path: String, text: &str| {
        std::fs::write(&path, text).expect("written");
        path
    };
    let paths = [
        written(format!("{config}/app.properties"), "color=blue\n"),
        written(format!("{config}/id_rsa"), "not a key\n"),
        written(format!("{held}/data.txt"), "d\n"),
        written(world.folder.at("outside.txt"), "o\n"),
    ];
    written(format!("{held}/lab.yaml"), "apiVersion: v1\n");
    Roots {
        world,
        config,
        held,
        paths,
    }
}

fn from_file(file: &str) -> Value {
    json!([
        "create",
        "configmap",
        "web-config",
        "-n",
        "shop",
        format!("--from-file={file}")
    ])
}

async fn ask_lab(env: &Env, args: Value) -> (String, bool) {
    let answer = agent::call(env, "kubectl", json!({"cluster": "lab", "args": args})).await;
    (answer.text, answer.is_error)
}

async fn answers(env: &Env, paths: &[String]) -> Vec<(String, bool)> {
    let mut answers = Vec::new();
    for file in paths {
        answers.push(ask_lab(env, from_file(file)).await);
    }
    answers
}

fn refused(reason: &str) -> (String, bool) {
    (format!("REFUSED (kube lab): {reason}"), true)
}

const CREATES: [&str; 2] = ["get ...", "create configmap ..."];

fn with_roots(roots: &Roots, extra: &[(&str, &str)]) -> (World, Env) {
    let lab = json!({"name": "lab", "kubeconfig": format!("{}/lab.yaml", roots.held), "proxyPort": free_port(),
        "fileRoots": [roots.config, roots.held], "allow": CREATES});
    let world = World::new(&json!({"kubernetes": [lab]}));
    let mut env = env_of(&world, extra);
    kubectl::with_kubectl(&world.folder, &mut env);
    (world, env)
}

#[tokio::test(flavor = "multi_thread")]
async fn from_file_gets_the_same_four_answers_after_a_reconnect() {
    let roots = roots();
    let (world, env) = with_roots(&roots, &[]);
    let run = begin(world, env).await;
    let before = run.record("lab");
    assert_eq!(before["fileRoots"], json!([roots.config, roots.held]));
    let protected = before["protected"].as_array().expect("protected");
    assert!(
        protected
            .iter()
            .any(|p| p == &json!(format!("{}/lab.yaml", roots.held))),
        "{before}"
    );
    assert!(before.get("protectedProblem").is_none());
    let first = answers(&run.env, &roots.paths).await;
    assert!(!first[0].1 && first[0].0.contains("--from-file="), "{first:?}");
    let secret = "--from-file is refused: id_rsa looks like a file that holds secrets";
    let held = "--from-file is refused: the fileRoots folder that holds this path cannot be used: folder contains a file \
        that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the \
        --tls-key file of ksproxy expose)";
    let outside = "--from-file path is outside the configured fileRoots";
    assert_eq!(first[1..], [refused(secret), refused(held), refused(outside)]);
    assert_eq!(run.reconnect("lab").await, up("kube lab"));
    assert_eq!(run.record("lab"), before);
    assert_eq!(answers(&run.env, &roots.paths).await, first);
    run.stop().await;
    drop(roots.world);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_that_could_not_be_read_at_the_begin_keeps_from_file_refused_after_its_fix() {
    let roots = roots();
    let kubeconfig = roots.world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
    let lab = json!({"name": "lab", "kubeconfig": kubeconfig, "proxyPort": free_port(), "description": "lab cluster",
        "fileRoots": [roots.config], "allow": CREATES});
    // web1 opens, so that start runs; lab is skipped at the begin, by its ports.
    let world = World::new(
        &json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
        "kubernetes": [lab]}),
    );
    let projects = world.folder.at("c/projects");
    ksp_base::paths::ensure_dir(&projects).expect("the folder");
    let bad = format!("{projects}/shop.json");
    std::fs::write(&bad, "not json").expect("written");
    let mut env = env_of(&world, &[]);
    kubectl::with_kubectl(&world.folder, &mut env);
    let run = begin(world, env).await;
    let err = run.term.err.text();
    let why = format!("cannot read {bad} to check its ports");
    assert!(
        err.lines()
            .any(|l| l.starts_with("kube  SKIPPED  lab") && l.ends_with(&why)),
        "{err}"
    );
    assert_eq!(run.record("lab"), Value::Null);
    std::fs::remove_file(&bad).expect("removed");
    assert_eq!(run.reconnect("lab").await, up("kube lab"));
    let record = run.record("lab");
    assert_eq!(
        (&record["fileRoots"], &record["protectedProblem"]),
        (&json!([roots.config]), &json!(true))
    );
    assert!(
        record["protected"]
            .as_array()
            .expect("protected")
            .iter()
            .any(|p| p == &json!(kubeconfig))
    );
    let not = "--from-file is refused: the files that ksproxy protects could not be worked out";
    assert_eq!(ask_lab(&run.env, from_file(&roots.paths[0])).await, refused(not));
    let other = ask_lab(&run.env, json!(["get", "pods", "-n", "shop"])).await;
    assert!(!other.1, "{other:?}");
    run.stop().await;
    drop(roots.world);
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_cluster_is_connecting_from_file_is_refused_as_every_call() {
    let roots = roots();
    // A proxy that stays up after SIGTERM: its close takes 2 seconds, and lab is connecting meanwhile.
    let (world, env) = with_roots(&roots, &[("KSP_FAKE_IGNORE_TERM", "1")]);
    let run = begin(world, env).await;
    let before = run.record("lab");
    let socket = run.world.state("s/ctl-sock");
    let pending = tokio::spawn(async move { ask_control(&socket, "lab", |_| true).await });
    run.term
        .until("lab to be connecting", |_| run.record("lab")["state"] == "connecting")
        .await;
    let connecting = refused("this target is being connected again by the owner; try again in a moment");
    assert_eq!(ask_lab(&run.env, from_file(&roots.paths[0])).await, connecting);
    let mut wanted = before.clone();
    wanted["state"] = "connecting".into();
    assert_eq!(run.record("lab"), wanted);
    assert_eq!(pending.await.expect("no panic"), Asked::End(true));
    assert_eq!(run.record("lab"), before);
    run.stop().await;
    drop(roots.world);
}

// A stand-in MCP server whose tool list is a file, read again at each tools/list.
fn mcp_server(world: &World, name: &str, tools: &Value) -> (String, String) {
    let list = world.folder.at(&format!("{name}-tools.json"));
    std::fs::write(&list, js::stringify(tools)).expect("written");
    let script = agent::MCP.replace(
        r#"r='"result":{"tools":[{"name":"get_issue","description":"x","inputSchema":{"type":"object"}}]}' ;;"#,
        &format!(r#"r="\"result\":{{\"tools\":$(cat '{list}')}}" ;;"#),
    );
    assert!(script.contains(&list), "the stand-in was changed");
    (world.folder.script(name, &script), list)
}

fn tool(name: &str, size: usize) -> Value {
    json!({"name": name, "description": format!("the tool {name}"),
        "inputSchema": {"type": "object", "properties": {"q": {"type": "string", "description": "x".repeat(size)}}}})
}

fn names_of(file: &Value, target: &str) -> Vec<String> {
    let tools = file["tools"].as_array().expect("tools").iter();
    tools
        .filter(|t| t["target"] == target)
        .map(|t| js::to_text(&t["definition"]["name"]))
        .collect()
}

fn entries_of(file: &Value, target: &str) -> Vec<Value> {
    file["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter(|t| t["target"] == target)
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_reconnect_the_tools_file_holds_the_new_list_and_the_session_keeps_its_pid() {
    let scratch = World::new(&json!({}));
    let (server, list) = mcp_server(&scratch, "cloudflare", &json!([tool("search", 1)]));
    let world = World::new(
        &json!({"mcp": [{"name": "cloudflare", "command": [server], "description": "cf",
        "allow": ["search", "fetch"]}]}),
    );
    let env = env_of(&world, &[]);
    let run = begin(world, env).await;
    let before = run.json("mcp-tools.json");
    assert_eq!(names_of(&before, "cloudflare"), ["cloudflare__search"]);
    assert_eq!(run.record("cloudflare")["tools"], json!(["search"]));
    let session = run.session();
    std::fs::write(&list, js::stringify(&json!([tool("search", 1), tool("fetch", 1)]))).expect("written");
    assert_eq!(run.reconnect("cloudflare").await, up("mcp cloudflare"));
    let now = run.json("mcp-tools.json");
    assert_eq!(
        names_of(&now, "cloudflare"),
        ["cloudflare__search", "cloudflare__fetch"]
    );
    assert_eq!(
        (&now["pid"], &now["processStartedAt"]),
        (&before["pid"], &before["processStartedAt"])
    );
    assert_eq!(run.record("cloudflare")["tools"], json!(["search", "fetch"]));
    for key in ["pid", "processStartedAt", "startedAt"] {
        assert_eq!(run.session()[key], session[key], "{key}");
    }
    run.stop().await;
    drop(scratch);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "with start: session.json still names the tools that the budget cut"]
async fn a_reconnect_over_the_budget_of_the_session_cuts_only_its_own_list() {
    const SIZE: usize = 50_000;
    let names: Vec<String> = (0..14).map(|i| format!("t{i:02}")).collect();
    let big = |count: usize| Value::Array(names[..count].iter().map(|n| tool(n, SIZE)).collect());
    let scratch = World::new(&json!({}));
    let (one, list_one) = mcp_server(&scratch, "m1", &big(12));
    let (two, _) = mcp_server(&scratch, "m2", &big(12));
    let entry = |name: &str, server: &str| json!({"name": name, "command": [server], "description": format!("{name} server"), "allow": names});
    let world = World::new(&json!({"mcp": [entry("m1", &one), entry("m2", &two)]}));
    let env = env_of(&world, &[]);
    let run = begin(world, env).await;
    let tools = || run.json("mcp-tools.json");
    // The count of each UP entry of the audit log, in order.
    let counts = || -> Vec<String> {
        let log = run.world.log();
        let ups = log.iter().filter(|e| e["event"] == "target_up");
        ups.map(|e| format!("{} {}", js::to_text(&e["target"]), js::to_text(&e["count"])))
            .collect()
    };
    // The lines that say that a list was cut, as they end, from the given place.
    let cuts = |from: usize| -> Vec<String> {
        let text = run.term.err.text()[from..].to_owned();
        let said = text.lines().filter(|l| l.contains("more tools are not exported"));
        said.map(|l| {
            let words: Vec<&str> = l.split(' ').filter(|w| !w.is_empty()).collect();
            let at = words.iter().position(|w| *w == "m1" || *w == "m2").expect("a target");
            format!("{} {}", words[at], words[at + 1])
        })
        .collect()
    };
    // At start m1 fits whole and m2 is cut.
    let start = tools();
    assert_eq!(names_of(&start, "m1").len(), 12);
    let kept2 = names_of(&start, "m2").len();
    assert!(kept2 > 0 && kept2 < 12, "{kept2}");
    assert_eq!(cuts(0), [format!("m2 {}", 12 - kept2)]);
    assert_eq!(run.record("m2")["tools"].as_array().expect("tools").len(), kept2);
    assert_eq!(
        counts(),
        ["m1 12 of 12 tools".to_owned(), format!("m2 {kept2} of 12 tools")]
    );
    let of_two = entries_of(&start, "m2");
    let record_two = run.record("m2");

    // m1 grew: its reconnect cuts m1 only.
    std::fs::write(&list_one, js::stringify(&big(14))).expect("written");
    let from = run.term.err.text().len();
    assert_eq!(run.reconnect("m1").await, up("mcp m1"));
    let now = tools();
    assert_eq!(entries_of(&now, "m2"), of_two);
    assert_eq!(run.record("m2"), record_two);
    let kept1 = names_of(&now, "m1").len();
    assert!(kept1 > 0 && kept1 < 14, "{kept1}");
    assert_eq!(counts().last(), Some(&format!("m1 {kept1} of 14 tools")));
    assert_eq!(run.record("m1")["tools"], json!(names[..kept1]));
    assert_eq!(cuts(from), [format!("m1 {}", 14 - kept1)]);
    assert_eq!(
        (&now["pid"], &now["processStartedAt"]),
        (&start["pid"], &start["processStartedAt"])
    );

    // A reconnect of m1 that fails: m1 leaves the file, and m2 keeps its list; nothing is said of a cut.
    std::fs::write(&list_one, "not a list").expect("written");
    let from = run.term.err.text().len();
    assert_eq!(run.reconnect("m1").await.1, Asked::End(false));
    assert_eq!(entries_of(&tools(), "m2"), of_two);
    assert_eq!(tools()["tools"].as_array().expect("tools").len(), of_two.len());
    assert_eq!(run.record("m2"), record_two);
    assert!(cuts(from).is_empty());

    // m1 shrank: it opens whole. Then m2 gets its whole list, which fits now.
    std::fs::write(&list_one, js::stringify(&big(2))).expect("written");
    let from = run.term.err.text().len();
    assert_eq!(run.reconnect("m1").await, up("mcp m1"));
    let of_one = entries_of(&tools(), "m1");
    assert_eq!(of_one.len(), 2);
    assert_eq!(counts().last().map(String::as_str), Some("m1 2 of 2 tools"));
    assert_eq!(run.reconnect("m2").await, up("mcp m2"));
    let now = tools();
    assert_eq!(entries_of(&now, "m1"), of_one);
    assert_eq!(names_of(&now, "m2").len(), 12);
    assert_eq!(counts().last().map(String::as_str), Some("m2 12 of 12 tools"));
    let order: Vec<String> = now["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| js::to_text(&t["target"]))
        .collect();
    assert_eq!(order, [vec!["m1"; 2], vec!["m2"; 12]].concat());
    assert_eq!(run.record("m2")["tools"], json!(names[..12]));
    assert!(cuts(from).is_empty());
    run.stop().await;
    drop(scratch);
}
