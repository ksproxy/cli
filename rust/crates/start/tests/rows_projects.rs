//! test/projects-sessions.test.js: projects side by side, each a start of its own, through start itself.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl_rows.rs"]
mod kubectl;
#[path = "support/live_kind.rs"]
mod live_kind;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::broker::Answer;
use ksp_base::traits::{Kinds, Tool};
use ksp_base::{Env, js};
use ksp_start::start::StartOptions;
use live_kind::{Control, kind_of, lock};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch, plain, project};

const TOKENS: [(&str, &str, &str); 2] = [
    ("shop", "VAULT_SHOP_TOKEN", "Qshop-S3CR3T-4f1c9a-unmistakable"),
    (
        "ops",
        "VAULT_OPS_TOKEN",
        "Qops-S3CR3T-77d0e2b5c3-unmistakable-and-longer",
    ),
];

fn kinds() -> Arc<Kinds> {
    let mut vault = kind_of!("vault", Arc::new(Control::default()));
    vault.tokens = true;
    vault.tool = &Tool {
        name: "vault_read",
        name_key: "target",
        detail_key: "command",
        detail: ksp_base::traits::Detail::Text,
    };
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(vault));
    Arc::new(kinds)
}

fn environment(world: &World) -> Env {
    let mut env = env_of(world, &[("KSPROXY_HEALTH_MS", "60000")]);
    env.extend(TOKENS.map(|(_, name, value)| (name.to_owned(), value.to_owned())));
    env
}

fn of(env: &Env, name: Option<&str>) -> Env {
    let mut env = env.clone();
    if let Some(name) = name {
        env.insert("KSPROXY_PROJECT".into(), name.into());
    }
    env
}

fn started(env: &Env, name: Option<&str>) -> Term {
    let all = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let kinds = kinds();
    launch(&of(env, name), all, plain(), move |host, _| host.kinds = kinds)
}

async fn call(env: &Env, name: Option<&str>, tool: &str, args: Value) -> Answer {
    let mut env = of(env, name);
    env.insert("KSPROXY_FAKE_SHELL".into(), "1".into());
    let kinds = kinds();
    let stderr = |_: &str| {};
    let context = CallContext::new(
        &kinds,
        &ksp_wire::broker::Link,
        &env,
        &stderr,
        &ksp_wire::listen_status::key_file,
    );
    call_tool(tool, &args, &context).await
}

fn state_of(world: &World, name: Option<&str>) -> String {
    match name {
        Some(name) => world.state(&format!("p/{name}")),
        None => world.folder.at("s"),
    }
}

fn read_json(file: &str) -> Value {
    js::parse(&std::fs::read_to_string(file).expect(file)).expect("JSON")
}

fn session_of(world: &World, name: Option<&str>) -> Value {
    read_json(&format!("{}/session/session.json", state_of(world, name)))
}

fn audit_of(world: &World, name: Option<&str>) -> Vec<Value> {
    let log = std::fs::read_to_string(format!("{}/logs/audit.log", state_of(world, name))).expect("the log");
    log.lines().filter_map(|line| js::parse(line).ok()).collect()
}

fn calls_of(world: &World, name: Option<&str>) -> Vec<String> {
    audit_of(world, name)
        .iter()
        .filter(|e| e.get("tool").is_some() && e["event"] != "call_start")
        .map(|e| {
            ["tool", "decision", "target", "command"]
                .map(|key| js::to_text(&e[key]))
                .join(" ")
        })
        .collect()
}

fn fields_of(session: &Value, keys: &[&str]) -> Vec<String> {
    let targets = session["targets"].as_array().expect("targets");
    targets
        .iter()
        .map(|t| {
            keys.iter()
                .map(|key| js::to_text(&t[*key]))
                .collect::<Vec<_>>()
                .join(":")
        })
        .collect()
}

fn mode(path: &str) -> u32 {
    std::fs::metadata(path).expect(path).permissions().mode() & 0o777
}

fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

fn names_in(folder: &str) -> Vec<String> {
    let entries = std::fs::read_dir(folder).expect(folder);
    entries
        .map(|e| e.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect()
}

// Every entry under a folder: a folder with its mode, a socket, or a file with its text.
fn tree(folder: &str, skip: &str) -> BTreeMap<String, String> {
    fn walk(at: &std::path::Path, rel: &str, skip: &str, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(at).expect("the folder") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            if rel.is_empty() && name == skip {
                continue;
            }
            let key = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let kind = entry.file_type().expect("its type");
            if kind.is_dir() {
                let mode = entry.metadata().expect("its mode").permissions().mode() & 0o777;
                out.insert(key.clone(), format!("folder {mode:o}"));
                walk(&entry.path(), &key, skip, out);
            } else if kind.is_file() {
                out.insert(
                    key,
                    String::from_utf8_lossy(&std::fs::read(entry.path()).expect("read")).into_owned(),
                );
            } else {
                out.insert(key, "socket".into());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(std::path::Path::new(folder), "", skip, &mut out);
    out
}

// A model provider that approves every command and keeps what it was asked.
struct Provider {
    seen: Arc<Mutex<Vec<Value>>>,
    base_url: String,
}

fn provider() -> Provider {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let base_url = format!("http://{}/v1", listener.local_addr().expect("its address"));
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = seen.clone();
    // It ends with the test program.
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.expect("a connection");
            let mut reader = BufReader::new(socket.try_clone().expect("the socket"));
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim_ascii().parse().expect("a length");
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).expect("the body");
            let asked = js::parse(&String::from_utf8_lossy(&body)).expect("JSON");
            let asked = js::parse(&js::to_text(&asked["messages"][1]["content"])).expect("JSON");
            lock(&kept).push(asked);
            let content = js::stringify(&json!({"verdict": "allow", "certainty": "sure", "reason": "fine"}));
            let answer = js::stringify(&json!({"choices": [{"message": {"content": content}}]}));
            let _ = write!(
                socket,
                "HTTP/1.1 200 x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    Provider { seen, base_url }
}

// An ssh server, a local folder and a command target, all named alike in every project; a vault target in shop and ops,
// and there a review of the ssh server by the project's own model provider.
fn inventory_of(world: &World, who: &str, reviewer: Option<&Provider>) -> Value {
    let cwd = world.folder.at(&format!("proj-{who}"));
    std::fs::create_dir_all(&cwd).expect("the folder");
    std::fs::write(format!("{cwd}/who.txt"), format!("{who} files\n")).expect("written");
    let program = world
        .folder
        .script("client", "#!/bin/sh\nprintf '{\"cwd\":\"%s\"}\\n' \"$(pwd -P)\"\n");
    let mut inventory = json!({
        "ssh": [{"name": "web1", "host": format!("web1.{who}.example"), "description": format!("{who} web box"),
            "allow": ["uptime", "cat *"]}],
        "local": [{"name": "infra", "cwd": cwd, "description": format!("{who} repo"), "allow": ["cat *"]}],
        "command": [{"name": "rep", "program": program, "description": format!("{who} reports"), "allow": ["summary"]}],
    });
    if let Some((_, variable, _)) = TOKENS.iter().find(|t| t.0 == who) {
        inventory["vault"] = json!([{"name": "v1", "tokenEnv": variable, "description": format!("{who} vault"),
            "allow": ["read *"]}]);
    }
    if let Some(reviewer) = reviewer {
        inventory["ssh"][0]["review"] = json!({"reviewer": "r1", "policy": format!("{who} policy")});
        inventory["reviewers"] = json!({"r1": {"baseUrl": reviewer.base_url, "model": "m"}});
    }
    inventory
}

// Tests 1 to 5 of the JavaScript, which share one world.
#[tokio::test(flavor = "multi_thread")]
async fn projects_side_by_side_each_keep_to_their_own_folders_targets_and_log() {
    let providers = [provider(), provider()];
    let world = World::new(&json!({}));
    let default = inventory_of(&world, "default", None);
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&default)).expect("written");
    project(&world, "shop", &inventory_of(&world, "shop", Some(&providers[0])));
    project(&world, "ops", &inventory_of(&world, "ops", Some(&providers[1])));
    let env = environment(&world);
    let root = world.folder.at("s");
    // The root and its p folder exist already and are open to others: the start of a project makes both private again.
    std::fs::create_dir_all(world.state("p")).expect("the folder");
    for folder in [root.clone(), world.state("p")] {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).expect("opened");
    }

    // 1. Each with its files in its own folder, marked with its project, the folders on the way private.
    let shop = started(&env, Some("shop"));
    shop.shows("Leave this running").await;
    let ops = started(&env, Some("ops"));
    ops.shows("Leave this running").await;
    for folder in [
        root.clone(),
        world.state("p"),
        world.state("p/shop"),
        world.state("p/ops"),
    ] {
        assert_eq!(mode(&folder), 0o700, "{folder}");
    }
    for (name, run) in [("shop", &shop), ("ops", &ops)] {
        let folder = state_of(&world, Some(name));
        for part in ["session", "s", "logs"] {
            assert_eq!(mode(&format!("{folder}/{part}")), 0o700, "{part}");
        }
        let session = session_of(&world, Some(name));
        assert_eq!(session["project"], name);
        let states = fields_of(&session, &["kind", "name", "state"]);
        assert_eq!(
            states,
            ["ssh:web1:up", "local:infra:up", "command:rep:up", "vault:v1:up"]
        );
        assert_eq!(session["targets"][0]["host"], format!("web1.{name}.example"));
        assert_eq!(session["targets"][0]["socket"], format!("{folder}/s/ssh-web1"));
        for socket in ["review-sock", "call-sock"] {
            assert!(exists(&format!("{folder}/s/{socket}")), "{socket}");
        }
        let agent = std::fs::read_to_string(format!("{folder}/session/AGENT.md")).expect("AGENT.md");
        assert!(
            agent.starts_with(&format!("# ksproxy session: project {name}\n\nThe user has opened")),
            "{agent}"
        );
        let config = read_json(&format!("{folder}/session/mcp.json"));
        let args: Vec<String> = config["mcpServers"]["ksproxy"]["args"]
            .as_array()
            .expect("args")
            .iter()
            .map(js::to_text)
            .collect();
        assert!(
            args.ends_with(&["mcp".into(), "--project".into(), name.into()]),
            "{args:?}"
        );
        let out = run.out.text();
        assert!(out.contains(&format!("Session folder: {folder}/session\n")), "{out}");
        assert!(
            out.contains(&format!(
                "Connect your agent (once): ksproxy mcp-template claude --project {name}\n"
            )),
            "{out}"
        );
        let starts: Vec<Value> = audit_of(&world, Some(name))
            .into_iter()
            .filter(|e| e["event"] == "session_start")
            .collect();
        assert!(starts.len() == 1 && starts[0]["project"] == name, "{starts:?}");
    }
    for part in ["session", "s", "logs", "run"] {
        assert!(!exists(&format!("{root}/{part}")), "{part}");
    }

    // 2. Each lists and reaches only its own targets, sockets, secrets, reviewer, working folder and log.
    let none = "No active session. Ask the user to run `ksproxy start` in their terminal.";
    let answer = call(&env, None, "ssh_exec", json!({"server": "web1", "command": "uptime"})).await;
    assert_eq!((answer.text.as_str(), answer.is_error), (none, true));
    for (index, name) in ["shop", "ops"].into_iter().enumerate() {
        let folder = state_of(&world, Some(name));
        let ssh_log = world.folder.at(&format!("ssh-{name}.log"));
        let mut env = env.clone();
        env.insert("KSPROXY_FAKE_LOG".into(), ssh_log.clone());
        let listed = call(&env, Some(name), "list_targets", json!({})).await;
        assert!(!listed.is_error, "{}", listed.text);
        let described = fields_of(
            &js::parse(&listed.text).expect("JSON"),
            &["kind", "name", "description", "state"],
        );
        let wanted = [
            "ssh:web1:web box",
            "local:infra:repo",
            "command:rep:reports",
            "vault:v1:vault",
        ]
        .map(|w| {
            let (head, what) = w.rsplit_once(':').expect("three");
            format!("{head}:{name} {what}:up")
        });
        assert_eq!(described, wanted);

        let who = world.folder.at(&format!("proj-{name}/who.txt"));
        let ssh = call(
            &env,
            Some(name),
            "ssh_exec",
            json!({"server": "web1", "command": format!("cat {who}")}),
        )
        .await;
        assert_eq!(ssh.text, format!("exit code: 0\n--- stdout ---\n{name} files"));
        // The state check and the call both went through this project's own master socket and ssh_config.
        let sent = std::fs::read_to_string(&ssh_log).expect("the log of ssh");
        let check = sent.lines().find(|l| l.contains("|-O|")).expect("a check");
        assert!(check.contains(&format!("-S|{folder}/s/ssh-web1|")), "{check}");
        let config = format!("{folder}/session/ssh_config");
        assert!(sent.lines().any(|l| l.contains(&format!("-F|{config}|"))), "{sent}");
        let text = std::fs::read_to_string(&config).expect("ssh_config");
        assert!(text.contains(&format!("ControlPath {folder}/s/ssh-web1\n")), "{text}");

        let local = call(
            &env,
            Some(name),
            "local_exec",
            json!({"target": "infra", "command": "cat who.txt"}),
        )
        .await;
        assert_eq!(local.text, format!("exit code: 0\n--- stdout ---\n{name} files"));
        let command = call(
            &env,
            Some(name),
            "command_exec",
            json!({"target": "rep", "command": "summary"}),
        )
        .await;
        assert!(!command.is_error, "{}", command.text);
        let cwd = format!("\"cwd\":\"<ksproxy>/p/{name}/run/cmd-");
        assert!(command.text.contains(&cwd), "{}", command.text);
        let read = call(
            &env,
            Some(name),
            "vault_read",
            json!({"target": "v1", "command": format!("read {name}")}),
        )
        .await;
        let length = TOKENS[index].2.len();
        let wanted = format!("exit code: 0\n--- stdout ---\nvault v1: read {name} with a token of {length} characters");
        assert_eq!(read.text, wanted);

        let other = lock(&providers[1 - index].seen).len();
        let reviewed = call(
            &env,
            Some(name),
            "ssh_exec",
            json!({"server": "web1", "command": "true"}),
        )
        .await;
        assert!(!reviewed.is_error, "{}", reviewed.text);
        let asked =
            json!({"policy": format!("{name} policy"), "target": {"kind": "ssh", "name": "web1"}, "command": ["true"]});
        assert_eq!(*lock(&providers[index].seen), [asked]);
        assert_eq!(
            lock(&providers[1 - index].seen).len(),
            other,
            "the reviewer of the other project is never asked"
        );

        for answer in [&listed, &ssh, &local, &command, &read, &reviewed] {
            assert!(TOKENS.iter().all(|t| !answer.text.contains(t.2)), "{}", answer.text);
        }
        let wanted = [
            format!("ssh_exec allowed web1 cat {who}"),
            "local_exec allowed infra cat who.txt".into(),
            "command_exec allowed rep summary".into(),
            format!("vault_read allowed v1 read {name}"),
            "ssh_exec allowed web1 true".into(),
        ];
        assert_eq!(calls_of(&world, Some(name)), wanted);
        assert_eq!(names_in(&format!("{folder}/run")), Vec::<String>::new());
    }

    // 3. The default start, and its calls, leave every project folder exactly as it was.
    let before = tree(&world.state("p"), "");
    let own = started(&env, None);
    own.shows("Leave this running").await;
    let session = session_of(&world, None);
    assert!(session.get("project").is_none());
    let states = fields_of(&session, &["kind", "name", "state"]);
    assert_eq!(states, ["ssh:web1:up", "local:infra:up", "command:rep:up"]);
    assert_eq!(session["targets"][0]["socket"], format!("{root}/s/ssh-web1"));
    let agent = std::fs::read_to_string(format!("{root}/session/AGENT.md")).expect("AGENT.md");
    assert!(agent.starts_with("# ksproxy session\n\nThe user has opened"), "{agent}");
    let config = read_json(&format!("{root}/session/mcp.json"));
    let args: Vec<String> = config["mcpServers"]["ksproxy"]["args"]
        .as_array()
        .expect("args")
        .iter()
        .map(js::to_text)
        .collect();
    assert_eq!(args.last().map(String::as_str), Some("mcp"), "{args:?}");
    let out = own.out.text();
    assert!(
        out.contains("Connect your agent (once): ksproxy mcp-template claude\n"),
        "{out}"
    );
    let starts: Vec<Value> = audit_of(&world, None)
        .into_iter()
        .filter(|e| e["event"] == "session_start")
        .collect();
    assert!(starts[0].get("project").is_none());
    let listed = call(&env, None, "list_targets", json!({})).await;
    let described = fields_of(
        &js::parse(&listed.text).expect("JSON"),
        &["kind", "name", "description"],
    );
    assert_eq!(
        described,
        [
            "ssh:web1:default web box",
            "local:infra:default repo",
            "command:rep:default reports"
        ]
    );
    let who = world.folder.at("proj-default/who.txt");
    let ssh = call(
        &env,
        None,
        "ssh_exec",
        json!({"server": "web1", "command": format!("cat {who}")}),
    )
    .await;
    assert_eq!(ssh.text, "exit code: 0\n--- stdout ---\ndefault files");
    let local = call(
        &env,
        None,
        "local_exec",
        json!({"target": "infra", "command": "cat who.txt"}),
    )
    .await;
    assert_eq!(local.text, "exit code: 0\n--- stdout ---\ndefault files");
    let command = call(
        &env,
        None,
        "command_exec",
        json!({"target": "rep", "command": "summary"}),
    )
    .await;
    assert!(
        command.text.contains("\"cwd\":\"<ksproxy>/run/cmd-"),
        "{}",
        command.text
    );
    let read = call(
        &env,
        None,
        "vault_read",
        json!({"target": "v1", "command": "read default"}),
    )
    .await;
    assert_eq!(
        (read.text.as_str(), read.is_error),
        ("unknown vault target \"v1\". Open targets: none", true)
    );
    let refused = call(&env, None, "ssh_exec", json!({"server": "web1", "command": "hostname"})).await;
    assert!(
        refused.is_error && refused.text.starts_with("REFUSED (ssh web1): not on the allowlist"),
        "{}",
        refused.text
    );
    assert_eq!(providers.each_ref().map(|p| lock(&p.seen).len()), [1, 1]);
    let wanted = [
        format!("ssh_exec allowed web1 cat {who}"),
        "local_exec allowed infra cat who.txt".into(),
        "command_exec allowed rep summary".into(),
        "vault_read refused v1 read default".into(),
        "ssh_exec refused web1 hostname".into(),
    ];
    assert_eq!(calls_of(&world, None), wanted);
    assert_eq!(tree(&world.state("p"), ""), before);

    // 4. A second start of a running project, or of the running default, is refused and changes nothing.
    for name in [Some("shop"), None] {
        let before = tree(&state_of(&world, name), "");
        let (code, out, err) = started(&env, name).ended().await;
        assert_eq!(code, Ok(1));
        let pid = std::process::id();
        assert_eq!(
            err,
            format!("a session is already running (pid {pid}); stop it with Ctrl-C in its terminal\n")
        );
        assert_eq!(out, "");
        assert_eq!(tree(&state_of(&world, name), ""), before);
    }

    // 5. Stopping one project leaves the other project and the default running and untouched.
    let kept = (tree(&world.state("p/ops"), ""), tree(&root, "p"));
    let (code, _, err) = shop.stop().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("5 calls: 5 ok, 0 failed, 0 denied\n"), "{err}");
    let folder = state_of(&world, Some("shop"));
    assert!(!exists(&format!("{folder}/session/session.json")));
    for part in ["s", "run"] {
        assert_eq!(names_in(&format!("{folder}/{part}")), Vec::<String>::new());
    }
    assert_eq!((tree(&world.state("p/ops"), ""), tree(&root, "p")), kept);
    for name in [Some("ops"), None] {
        let ssh = call(&env, name, "ssh_exec", json!({"server": "web1", "command": "uptime"})).await;
        assert!(!ssh.is_error, "{}", ssh.text);
        let command = call(
            &env,
            name,
            "command_exec",
            json!({"target": "rep", "command": "summary"}),
        )
        .await;
        assert!(!command.is_error, "{}", command.text);
    }
    let read = call(
        &env,
        Some("ops"),
        "vault_read",
        json!({"target": "v1", "command": "read again"}),
    )
    .await;
    assert!(read.text.ends_with(&format!(
        "vault v1: read again with a token of {} characters",
        TOKENS[1].2.len()
    )));
    let gone = "No active session. Ask the user to run `ksproxy start --project shop` in their terminal.";
    let ssh = call(
        &env,
        Some("shop"),
        "ssh_exec",
        json!({"server": "web1", "command": "uptime"}),
    )
    .await;
    assert_eq!((ssh.text.as_str(), ssh.is_error), (gone, true));
    let listed = call(&env, Some("shop"), "list_targets", json!({})).await;
    assert_eq!((listed.text.as_str(), listed.is_error), (gone, false));
    let (code, _, err) = ops.stop().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("8 calls: 8 ok, 0 failed, 0 denied\n"), "{err}");
    let (code, _, err) = own.stop().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("7 calls: 5 ok, 0 failed, 2 denied\n"), "{err}");
    for name in [Some("shop"), Some("ops"), None] {
        let folder = state_of(&world, name);
        assert!(!exists(&format!("{folder}/session/session.json")), "{name:?}");
        assert_eq!(names_in(&format!("{folder}/s")), Vec::<String>::new());
    }
}

fn ports(count: usize) -> Vec<u16> {
    let held: Vec<_> = (0..count)
        .map(|_| std::net::TcpListener::bind("127.0.0.1:0").expect("a port"))
        .collect();
    held.iter()
        .map(|l| l.local_addr().expect("its address").port())
        .collect()
}

fn proxy_pid(world: &World, name: Option<&str>) -> i32 {
    let kept = read_json(&format!("{}/s/kube-lab.pid", state_of(world, name)));
    i32::try_from(kept["pid"].as_i64().expect("a pid")).expect("in range")
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn gone(pid: i32) {
    let started = std::time::Instant::now();
    while alive(pid) {
        assert!(started.elapsed().as_secs() < 30, "the process ends");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

fn cluster_world() -> (World, String, Env) {
    let world = World::new(&json!({}));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
    let mut env = environment(&world);
    kubectl::with_kubectl(&world.folder, &mut env);
    (world, kubeconfig, env)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cleanup_of_old_proxies_of_a_project_only_looks_at_its_own_folder() {
    let (world, kubeconfig, env) = cluster_world();
    let ports = ports(3);
    let lab = |who: &str, port: u16| {
        json!({"kubernetes": [{"name": "lab", "kubeconfig": kubeconfig, "proxyPort": port,
            "description": format!("{who} cluster"), "allow": ["get ..."]}]})
    };
    project(&world, "shop", &lab("shop", ports[0]));
    project(&world, "ops", &lab("ops", ports[1]));
    let own = lab("default", ports[2]);
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&own)).expect("written");
    let shop = started(&env, Some("shop"));
    shop.shows("Leave this running").await;
    let shop_proxy = proxy_pid(&world, Some("shop"));

    // A proxy that a killed run of ops left behind, recorded in the socket folder of ops.
    let script = world.folder.script("proxy", "#!/bin/sh\nwhile :; do sleep 1; done\n");
    let mut command = ksp_base::exec::command(&script, &env);
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.args(["proxy", "left"]);
    let mut left = ksp_base::started::spawn_alone(|| command.spawn()).expect("started");
    let pid = i32::try_from(left.id()).expect("in range");
    let born = ksp_base::session::process_start_time(pid).expect("its start");
    std::thread::sleep(std::time::Duration::from_millis(50));
    ksp_base::paths::ensure_dir(&world.state("p/ops/s")).expect("the folder");
    let kept = json!({"pid": pid, "startedAt": born});
    std::fs::write(world.state("p/ops/s/kube-old.pid"), js::stringify(&kept)).expect("written");
    let reaped = tokio::task::spawn_blocking(move || left.wait());

    let ops = started(&env, Some("ops"));
    ops.shows("Leave this running").await;
    let err = ops.err.text();
    assert!(
        err.starts_with("closed 1 proxy process(es) left by an earlier run\n"),
        "{err}"
    );
    reaped.await.expect("joined").expect("the leftover proxy is gone");
    let default = started(&env, None);
    default.shows("Leave this running").await;
    assert!(!default.err.text().contains("left by an earlier run"));

    assert!(alive(shop_proxy));
    assert!(std::net::TcpStream::connect(("127.0.0.1", ports[0])).is_ok());
    let listed = call(&env, Some("shop"), "list_targets", json!({})).await;
    let listed = fields_of(
        &js::parse(&listed.text).expect("JSON"),
        &["name", "description", "state"],
    );
    assert_eq!(listed, ["lab:shop cluster:up"]);
    let pids = [shop_proxy, proxy_pid(&world, Some("ops")), proxy_pid(&world, None)];
    assert!(pids[0] != pids[1] && pids[1] != pids[2] && pids[0] != pids[2]);
    for run in [shop, ops, default] {
        assert_eq!(run.stop().await.0, Ok(0));
    }
    for pid in pids {
        gone(pid).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_on_the_port_of_the_proxy_of_another_project_is_skipped_and_says_which() {
    let (world, kubeconfig, env) = cluster_world();
    let port = ports(1)[0];
    let inventory = |who: &str| {
        json!({"ssh": [{"name": "web1", "host": format!("web1.{who}.example"), "allow": ["uptime"]}],
            "kubernetes": [{"name": "lab", "kubeconfig": kubeconfig, "proxyPort": port, "allow": ["get ..."]}]})
    };
    project(&world, "shop", &inventory("shop"));
    let shop = started(&env, Some("shop"));
    shop.shows("Leave this running").await;
    let shop_proxy = proxy_pid(&world, Some("shop"));
    // The file of ops is written once shop runs, so shop opened its cluster.
    project(&world, "ops", &inventory("ops"));
    let ops = started(&env, Some("ops"));
    ops.shows("Leave this running").await;

    let message = format!("port {port} is also used by project shop; give each project its own port");
    let err = ops.err.text();
    assert!(
        err.lines()
            .any(|l| l.starts_with("kube  SKIPPED  lab") && l.ends_with(&message)),
        "{err}"
    );
    let skipped: Vec<String> = audit_of(&world, Some("ops"))
        .iter()
        .filter(|e| e["event"] == "target_skipped")
        .map(|e| ["kind", "target", "message"].map(|key| js::to_text(&e[key])).join("|"))
        .collect();
    assert_eq!(skipped, [format!("kube|lab|{message}")]);
    assert_eq!(
        fields_of(&session_of(&world, Some("ops")), &["kind", "name", "state"]),
        ["ssh:web1:up"]
    );
    assert!(!exists(&world.state("p/ops/s/kube-lab.pid")));
    let states = fields_of(&session_of(&world, Some("shop")), &["kind", "name", "state"]);
    assert_eq!(states, ["ssh:web1:up", "kubernetes:lab:up"]);
    assert!(alive(shop_proxy));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    assert_eq!(ops.stop().await.0, Ok(0));
    assert_eq!(shop.stop().await.0, Ok(0));
    gone(shop_proxy).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_session_of_a_project_each_answer_names_it() {
    let world = World::new(&json!({}));
    let env = environment(&world);
    let ops = "No active session. Ask the user to run `ksproxy start --project ops` in their terminal.";
    let own = "No active session. Ask the user to run `ksproxy start` in their terminal.";
    let uptime = json!({"server": "web1", "command": "uptime"});
    let answer = call(&env, Some("ops"), "ssh_exec", uptime.clone()).await;
    assert_eq!((answer.text.as_str(), answer.is_error), (ops, true));
    let listed = call(&env, Some("ops"), "list_targets", json!({})).await;
    assert_eq!((listed.text.as_str(), listed.is_error), (ops, false));
    let answer = call(&env, None, "ssh_exec", uptime).await;
    assert_eq!((answer.text.as_str(), answer.is_error), (own, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_given_a_project_that_breaks_the_rule_rejects_and_makes_no_folder() {
    let world = World::new(&json!({}));
    let env = environment(&world);
    let (code, out, err) = started(&env, Some("Shop")).ended().await;
    let rule = code.expect_err("it rejects");
    assert!(rule.contains("project"), "{rule}");
    assert_eq!(format!("{out}{err}"), "");
    assert!(!exists(&world.folder.at("s")));
}
