//! The halves of `doctor`, `check`, `log`, `status` and of the listener in the JavaScript tests whose `start` cases are
//! in ksp-start. CASES.md says which test covers what.

use std::collections::BTreeSet;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_agent::mcp::{How, OneProject, handle_message};
use ksp_base::local_folder::FOLDER_HOLDS_PROTECTED as HOLDS;
use ksp_base::stand_ins::{EchoKind, StandInTerminal};
use ksp_base::traits::{Kinds, Typed};
use ksp_base::{Env, js};
use ksp_commands::run_with;
use ksp_inventory::inventory::{load_inventory, sample_inventory};
use ksp_mcpkind::kind::McpKind;
use ksp_start::io::Io;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::{Host as StartHost, StartOptions};
use ksp_wire::broker::Link;
use serde_json::{Value, json};

use crate::auth::AuthServer;
use crate::common::{Keep, Ran, World, clock, host, kinds as real_kinds};
use crate::http::{self, Loopback};
use crate::live_kind::{Control, kind_of};
use crate::mcp_http::McpHttp;

async fn until(what: &str, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// `ksproxy WORDS` with these kinds, and a terminal that gives these answers.
async fn cli(words: &[&str], env: &Env, kinds: Arc<Kinds>, answers: &[&str]) -> Ran {
    let out = Arc::new(Keep::default());
    let err = Arc::new(Keep::default());
    let mut made = host(out.clone(), err.clone());
    made.kinds = kinds;
    let answers = answers.iter().map(|answer| Typed::Text((*answer).to_owned()));
    made.terminal = Some(Arc::new(StandInTerminal::new(answers)));
    let words = words.iter().map(|word| (*word).to_owned()).collect();
    let code = run_with(words, env.clone(), made).await;
    let out = out.text.lock().unwrap().clone();
    let err = err.text.lock().unwrap().clone();
    Ran { code, out, err }
}

/// A line of `doctor` as KIND NAME STATUS DETAIL, with one space between words.
fn has_line(text: &str, want: &str) -> bool {
    text.lines().any(|line| {
        let words: Vec<&str> = line.split(' ').filter(|word| !word.is_empty()).collect();
        let rest = words.get(1..).unwrap_or_default().join(" ");
        rest == want
    })
}

/// A session of `ksp_start::start` in this process.
struct Session {
    signals: ProcessSignals,
    out: Arc<Keep>,
    err: Arc<Keep>,
    done: tokio::task::JoinHandle<Result<i32, String>>,
    _input: std::io::PipeWriter,
}

async fn started(env: &Env, kinds: Arc<Kinds>, adjust: impl FnOnce(&mut StartHost)) -> Session {
    let (read, write) = std::io::pipe().expect("a pipe");
    let out = Arc::new(Keep::default());
    let err = Arc::new(Keep::default());
    let signals = ProcessSignals::listen().expect("listen");
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    let input = ksp_start::input::Input::from_fd(read.as_raw_fd());
    let mut made = StartHost::new(kinds, io, input, signals.clone());
    made.limits.opening_ms = 600_000;
    adjust(&mut made);
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let env = env.clone();
    let done = tokio::spawn(async move {
        let code = ksp_start::start::start(options, env, made).await;
        drop(read);
        code
    });
    let session = Session {
        signals,
        out,
        err,
        done,
        _input: write,
    };
    until("the session", || {
        assert!(!session.done.is_finished(), "{}", session.err.text.lock().unwrap());
        session.out.text.lock().unwrap().contains("Leave this running")
    })
    .await;
    session
}

impl Session {
    async fn stop(self) {
        self.signals.send(Signal::Interrupt);
        let code = self.done.await.expect("no panic");
        assert_eq!(code, Ok(0), "{}", self.err.text.lock().unwrap());
    }
}

// --- test/call-start.test.js: `log` and `status` ---

fn at(second: u32) -> String {
    format!("2026-11-20T12:00:{second:02}.000Z")
}

fn id(letter: char) -> String {
    std::iter::repeat_n(letter, 16).collect()
}

fn start_of(second: u32, letter: char, more: Value) -> Value {
    let mut entry = json!({"ts": at(second), "event": "call_start", "tool": "ssh_exec", "kind": "ssh", "target": "web1",
        "command": format!("cmd-{second}"), "callId": id(letter), "decision": "allowed", "rule": "r"});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        entry[key] = value;
    }
    entry
}

fn end_of(second: u32, start: &Value) -> Value {
    let mut entry = start.clone();
    for (key, value) in [
        ("ts", json!(at(second))),
        ("event", json!("call")),
        ("exitCode", json!(0)),
        ("timedOut", json!(false)),
        ("durationMs", json!(100)),
        ("stdoutBytes", json!(1)),
        ("stderrBytes", json!(0)),
    ] {
        entry[key] = value;
    }
    entry
}

async fn log(world: &World, more: &[&str]) -> Vec<String> {
    let mut words = vec!["log"];
    words.extend(more);
    let ran = world.run(&words).await;
    assert_eq!((ran.code, ran.err.as_str()), (0, ""), "{}", ran.out);
    ran.lines().into_iter().map(str::to_owned).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn log_shows_a_call_start_only_when_no_call_of_its_id_was_read_and_every_flag_works_on_it() {
    let world = World::new();
    let a = start_of(1, 'a', json!({}));
    let b = start_of(2, 'b', json!({"from": "192.0.2.7", "client": "claude-code"}));
    let mut c = start_of(
        5,
        'c',
        json!({"tool": "kubectl", "kind": "kube", "target": "lab", "args": ["get", "pods"]}),
    );
    c.as_object_mut().expect("an entry").shift_remove("command");
    let d = start_of(7, 'd', json!({"from": "192.0.2.7"}));
    let refused = json!({"ts": at(4), "event": "call", "tool": "ssh_exec", "kind": "ssh", "target": "web1",
        "command": "cat /etc/shadow", "decision": "refused", "reason": "long", "short": "not on allowlist"});
    let no_id = json!({"ts": at(6), "event": "call_start", "target": "web1", "command": "no-id"});
    let lines = [a.clone(), b, end_of(3, &a), refused, c, no_id, d.clone(), end_of(8, &d)];
    world.log("st/logs/audit.log", &lines);
    let line = |second: u32, rest: &str| format!("{}  {rest}", clock(&at(second)));
    let ended_d = line(
        8,
        "ssh   web1        ok          0.1s  from 192.0.2.7  cmd-7  (rule: r, out 1B, err 0B)",
    );
    let started_b = line(
        2,
        "ssh   web1        STARTED           from 192.0.2.7  cmd-2  (rule: r)",
    );
    let denied = line(
        4,
        "ssh   web1        DENIED            cat /etc/shadow  [not on allowlist]",
    );
    let all = log(&world, &[]).await;
    assert_eq!(
        all,
        [
            ended_d.clone(),
            line(6, "ssh   web1        STARTED           no-id"),
            line(5, "kube  lab         STARTED           get pods  (rule: r)"),
            denied.clone(),
            line(
                3,
                "ssh   web1        ok          0.1s  cmd-1  (rule: r, out 1B, err 0B)"
            ),
            started_b.clone(),
        ]
    );
    assert_eq!(log(&world, &["-n", "5"]).await, all[..5]);
    assert_eq!(log(&world, &["--denied"]).await, [denied]);
    // The call of d, ended, is one line with --from too.
    assert_eq!(log(&world, &["--from", "192.0.2.7"]).await, [ended_d, started_b]);
    let json: Vec<Value> = log(&world, &["--json"])
        .await
        .iter()
        .map(|line| js::parse(line).expect("JSON"))
        .collect();
    let mut written = lines.to_vec();
    written.reverse();
    assert_eq!(json, written);
    let two: Vec<String> = log(&world, &["--json", "-n", "2"])
        .await
        .iter()
        .map(|line| js::to_text(&js::parse(line).expect("JSON")["ts"]))
        .collect();
    assert_eq!(two, [at(8), at(7)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn log_pairs_a_call_start_in_a_rotated_file_with_its_end_in_a_newer_one() {
    let world = World::new();
    let d = start_of(1, 'd', json!({}));
    let e = start_of(2, 'e', json!({}));
    world.log("st/logs/audit-20261120-110000.log", &[d.clone(), e]);
    world.log("st/logs/audit.log", &[end_of(3, &d)]);
    let line = |second: u32, rest: &str| format!("{}  {rest}", clock(&at(second)));
    assert_eq!(
        log(&world, &[]).await,
        [
            line(
                3,
                "ssh   web1        ok          0.1s  cmd-1  (rule: r, out 1B, err 0B)"
            ),
            line(2, "ssh   web1        STARTED           cmd-2  (rule: r)"),
        ]
    );
    assert_eq!(log(&world, &["--json"]).await.len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn status_counts_the_calls_of_the_session_and_no_call_start() {
    let world = World::new();
    world.session("st/session", json!([]));
    let a = start_of(2, 'a', json!({}));
    let began = json!({"ts": at(1), "event": "session_start"});
    world.log(
        "st/logs/audit.log",
        &[began, a.clone(), end_of(3, &a), start_of(4, 'b', json!({}))],
    );
    let ran = world.run(&["status"]).await;
    let want = format!("\n  last call {} · 1 calls this session\n", clock(&at(3)));
    assert!(ran.out.ends_with(&want), "{ran:?}");
}

// test/broker-start.test.js: the half of `status` of a call socket that is gone.
#[tokio::test(flavor = "multi_thread")]
async fn status_shows_a_brokered_target_down_when_the_call_socket_is_gone() {
    let world = World::new();
    let target = json!({"kind": "command", "name": "r1", "description": "", "allow": ["*"], "state": "up"});
    world.session("st/session", json!([target]));
    let ran = world.run(&["status"]).await;
    assert_eq!(ran.code, 1, "{ran:?}");
    assert!(
        ran.lines()
            .iter()
            .any(|line| line.starts_with("  down  cmd ") && line.ends_with(" r1")),
        "{ran:?}"
    );
}

// --- test/projects-hints.test.js and test/projects-secrets.test.js: `check` ---

#[tokio::test(flavor = "multi_thread")]
async fn check_with_project_after_the_kind_says_where_the_flag_goes_in_both_spellings() {
    let world = World::new();
    let placement = "--project must come before the kind: ksproxy check --project NAME <kind> <name> <command...>\n\
        Usage: ksproxy <command>";
    for words in [
        &["check", "ssh", "--project", "shop", "web1", "uptime"][..],
        &["check", "ssh", "--project=shop", "web1", "uptime"],
        &["check", "kube", "--projectx", "lab", "get"],
    ] {
        let ran = world.run(words).await;
        assert_eq!((ran.code, ran.out.as_str()), (2, ""), "{words:?}");
        assert!(ran.err.starts_with(placement), "{ran:?}");
    }
}

// The folder `repo` holds a kubeconfig and a Kafka client file; `elsewhere` holds neither.
struct Repo {
    world: World,
    repo: String,
    elsewhere: String,
}

fn repo() -> Repo {
    let world = World::new();
    world.put("repo/deploy/ops-agent.yaml", "token: OPS-MADE-UP-TOKEN-0000\n");
    world.put("repo/deploy/client.properties", "sasl.password=MADE-UP-0000\n");
    world.put("elsewhere/a.txt", "a\n");
    let (repo, elsewhere) = (world.at("repo"), world.at("elsewhere"));
    Repo { world, repo, elsewhere }
}

fn web1() -> Value {
    json!({"name": "web1", "host": "web1.example.com", "allow": ["uptime"]})
}

fn local(name: &str, cwd: &str) -> Value {
    json!({"name": name, "cwd": cwd, "allow": ["cat *", "cat deploy/ops-agent.yaml"]})
}

impl Repo {
    fn kafka(&self) -> Value {
        json!({"name": "events", "bootstrap": "kafka1.example:9093",
            "clientConfig": self.world.at("repo/deploy/client.properties"), "allow": ["topics --list"]})
    }

    async fn check(&self, words: &[&str]) -> Ran {
        let mut line = vec!["check"];
        line.extend(words);
        self.world.run(&line).await
    }
}

fn denied(why: &str) -> (i32, String, String) {
    (1, format!("DENIED: {why}\n"), String::new())
}

fn answer(ran: Ran) -> (i32, String, String) {
    (ran.code, ran.out, ran.err)
}

#[tokio::test(flavor = "multi_thread")]
async fn check_refuses_a_local_folder_that_holds_a_file_another_inventory_file_names() {
    let made = repo();
    let kubeconfig = made.world.at("repo/deploy/ops-agent.yaml");
    made.world.inventory(json!({"ssh": [web1()], "kafka": [made.kafka()]}));
    let cluster = json!({"name": "lab", "kubeconfig": kubeconfig, "proxyPort": 8001, "allow": ["get ..."]});
    made.world.project("ops", json!({"kubernetes": [cluster]}));
    made.world
        .project("shop", json!({"ssh": [web1()], "local": [local("infra", &made.repo)]}));
    let words = ["--project", "shop", "local", "infra", "cat", "deploy/ops-agent.yaml"];
    assert_eq!(answer(made.check(&words).await), denied(HOLDS));
    // The other way round: the default never opens a folder that holds a file a project file names.
    made.world
        .inventory(json!({"ssh": [web1()], "local": [local("infra", &made.repo)]}));
    made.world.project("ops", json!({"kafka": [made.kafka()]}));
    let ran = made.check(&["local", "infra", "cat", "deploy/client.properties"]).await;
    assert_eq!(answer(ran), denied(HOLDS));
}

#[tokio::test(flavor = "multi_thread")]
async fn check_refuses_every_local_target_while_another_inventory_file_cannot_be_read() {
    let made = repo();
    let shop = json!({"ssh": [web1()], "local": [local("infra", &made.elsewhere), local("docs", &made.repo)]});
    made.world.project("shop", shop);
    let (ops, default) = (
        made.world.at("cfg/projects/ops.json"),
        made.world.at("cfg/inventory.json"),
    );
    for (broken, why) in [
        (false, format!("cannot read {ops} to protect the files it names")),
        (
            true,
            format!("cannot read {default} to protect the files it names: is not a regular file"),
        ),
    ] {
        if broken {
            std::fs::remove_file(&ops).expect("removed");
            made.world.dir("cfg/inventory.json");
        } else {
            made.world.put("cfg/projects/ops.json", "{\"kubernetes\": [");
        }
        let ran = made
            .check(&["--project", "shop", "local", "infra", "cat", "a.txt"])
            .await;
        assert_eq!(answer(ran), denied(&why));
        // A kind that does not protect files is checked as before.
        let ran = made.check(&["--project", "shop", "ssh", "web1", "uptime"]).await;
        assert_eq!(ran.out, "ALLOWED by rule: uptime\n", "{ran:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn check_refuses_a_local_folder_that_holds_an_extra_ca_file_of_this_inventory_or_of_another() {
    let made = repo();
    made.world.put("repo/deploy/proxy-root.pem", "a made-up CA file\n");
    let ca = made.world.at("repo/deploy/proxy-root.pem");
    let call = ["--project", "shop", "local", "infra", "cat", "a.txt"];
    let shop = |cas: Value| {
        let mut inventory = json!({"local": [local("infra", &made.repo)]});
        if !cas.is_null() {
            inventory["extraCaFiles"] = cas;
        }
        made.world.project("shop", inventory);
    };
    shop(json!([ca]));
    assert_eq!(answer(made.check(&call).await), denied(HOLDS));
    shop(Value::Null);
    made.world.inventory(json!({"extraCaFiles": [ca]}));
    assert_eq!(answer(made.check(&call).await), denied(HOLDS));
    // A file outside the folder leaves it open.
    made.world
        .inventory(json!({"extraCaFiles": [made.world.at("elsewhere/proxy-root.pem")]}));
    assert_eq!(made.check(&call).await.out, "ALLOWED by rule: cat *\n");
}

// --- test/kube-from-file.test.js: `check` ---

async fn check(world: &World, words: &[&str]) -> (i32, String, String) {
    let mut line = vec!["check"];
    line.extend(words);
    answer(world.run(&line).await)
}

fn allowed(rule: &str) -> (i32, String, String) {
    (0, format!("ALLOWED by rule: {rule}\n"), String::new())
}

const CREATE: &str = "create configmap ...";
const NOT_ABSOLUTE: &str = "--from-file needs an absolute path without a \"..\" part";
const COMMA: &str = "--from-file takes one path: a comma or a double quote is not allowed in it";

#[tokio::test(flavor = "multi_thread")]
async fn check_kube_decides_from_file_as_a_session_does_with_and_without_a_tunnel() {
    let world = World::new();
    world.put("config/app.properties", "a=1\n");
    world.put("outside.txt", "x\n");
    let (root, file) = (world.at("config"), world.at("config/app.properties"));
    let cluster = |name: &str, port: u32| json!({"name": name, "kubeconfig": "/srv/kube/lab.yaml", "proxyPort": port, "allow": ["get ...", CREATE]});
    let (mut lab, mut tunnelled) = (cluster("lab", 18101), cluster("lab-tun", 18102));
    lab["fileRoots"] = json!([root]);
    tunnelled["fileRoots"] = json!([root]);
    tunnelled["tunnel"] = json!({"host": "bastion1", "localPort": 18103, "remote": "127.0.0.1:6443"});
    world.inventory(json!({"kubernetes": [lab, tunnelled, cluster("lab-plain", 18104)]}));
    let inside = format!("--from-file={file}");
    let outside = format!("--from-file={}", world.at("outside.txt"));
    for name in ["lab", "lab-tun"] {
        let create = ["kube", name, "create", "configmap", "web-config", inside.as_str()];
        assert_eq!(check(&world, &create).await, allowed(CREATE), "{name}");
        let other = ["kube", name, "create", "configmap", "web-config", outside.as_str()];
        let why = "--from-file path is outside the configured fileRoots";
        let got = check(&world, &other).await;
        assert!(got.0 == 1 && got.1.starts_with(&format!("DENIED: {why}")), "{got:?}");
        let pods = ["kube", name, "get", "pods", "-n", "shop"];
        assert_eq!(check(&world, &pods).await, allowed("get ..."));
    }
    let plain = [
        "kube",
        "lab-plain",
        "create",
        "configmap",
        "web-config",
        inside.as_str(),
    ];
    let got = check(&world, &plain).await;
    let why = "DENIED: --from-file is refused because this target has no fileRoots configured";
    assert!(got.0 == 1 && got.1.starts_with(why), "{got:?}");
    assert_eq!(
        check(&world, &["kube", "lab-plain", "get", "pods"]).await,
        allowed("get ...")
    );
    // Another inventory file that cannot be read stops only --from-file.
    world.put("cfg/projects/ops.json", "{ not json");
    let create = ["kube", "lab", "create", "configmap", "web-config", inside.as_str()];
    let got = check(&world, &create).await;
    assert!(
        got.0 == 1 && got.1.starts_with("DENIED: ") && got.1.contains("could not be worked out"),
        "{got:?}"
    );
    assert_eq!(check(&world, &["kube", "lab", "get", "pods"]).await, allowed("get ..."));
    let secrets = check(&world, &["kube", "lab-plain", "get", "secrets"]).await;
    let why = "a secret resource is not allowed here: no rule of this target names it";
    assert_eq!(secrets, denied(why));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_two_inputs_of_the_review_are_refused_by_check_with_allow_any() {
    let world = World::new();
    world.put("outside/lab.yaml", "x\n");
    world.put("root/data/a.txt", "a\n");
    world.dir("root/a/sub");
    world.dir("outside/deep/dir");
    world.link(&world.at("outside/deep/dir"), "root/a/sub/lnk");
    let (root, lab) = (world.at("root"), world.at("outside/lab.yaml"));
    world.inventory(
        json!({"kubernetes": [{"name": "lab", "kubeconfig": "/srv/kube/lab.yaml", "proxyPort": 18111,
        "allow": "any", "fileRoots": [root]}]}),
    );
    for (flag, why) in [
        (format!("--from-file={lab},/../../../../..{root}/data"), COMMA),
        (format!("--from-file=k={lab},/../..{root}"), COMMA),
        (format!("--from-file={root}/a/sub/lnk/../.."), NOT_ABSOLUTE),
    ] {
        let words = ["kube", "lab", "create", "configmap", "x", flag.as_str()];
        let got = check(&world, &words).await;
        assert!(got.0 == 1 && got.1.starts_with(&format!("DENIED: {why}")), "{got:?}");
    }
    let good = format!("--from-file={root}/data");
    let words = ["kube", "lab", "create", "configmap", "x", good.as_str()];
    assert_eq!(check(&world, &words).await, allowed("any"));
}

#[tokio::test(flavor = "multi_thread")]
async fn check_kube_allows_a_file_under_a_root_named_kube_inside_another_root_in_both_orders() {
    let world = World::new();
    world.put("outer/.kube/conf.txt", "c\n");
    let (outer, inner) = (world.at("outer"), world.at("outer/.kube"));
    let entry = |name: &str, port: u32, roots: &[&String]| {
        json!({"name": name, "kubeconfig": "/srv/kube/lab.yaml", "proxyPort": port, "allow": [CREATE],
            "fileRoots": roots})
    };
    world.inventory(json!({"kubernetes": [
        entry("inner-first", 18121, &[&inner, &outer]),
        entry("outer-first", 18122, &[&outer, &inner]),
        entry("outer-only", 18123, &[&outer])]}));
    let flag = format!("--from-file={inner}/conf.txt");
    let words = |name: &'static str| ["kube", name, "create", "configmap", "x", flag.as_str()];
    for name in ["inner-first", "outer-first"] {
        assert_eq!(check(&world, &words(name)).await, allowed(CREATE), "{name}");
    }
    let why = "--from-file is refused: .kube looks like a file that holds secrets";
    assert_eq!(check(&world, &words("outer-only")).await, denied(why));
}

// --- test/mcp-start.test.js: `check` ---

const SLOW: &str = "this pattern can be very slow on some inputs";

#[tokio::test(flavor = "multi_thread")]
async fn check_takes_the_kind_word_mcp_a_tool_and_its_arguments_and_starts_no_server() {
    let world = World::new();
    let started_it = world.at("started");
    let target = json!({"name": "jira", "command": ["/bin/sh", "-c", format!(": > {started_it}")],
        "allow": ["get_issue", {"tool": "add_comment",
            "arguments": {"issue_key": "regex(SHOP-[0-9]+)", "body": "regex((a+)+)"}}],
        "arguments": {"cloudId": "c1"}});
    world.inventory(json!({"mcp": [target]}));
    let slow = format!("WARNING: mcp \"jira\": allow[1].arguments.body: {SLOW}\n");
    let got = check(&world, &["mcp", "jira", "get_issue"]).await;
    assert_eq!(got, (0, "ALLOWED by rule: get_issue\n".to_owned(), slow.clone()));
    let words = [
        "mcp",
        "jira",
        "add_comment",
        "{\"issue_key\":",
        "\"SHOP-3\",",
        "\"body\":",
        "\"aa\"}",
    ];
    let rule = "add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\",\"body\":\"regex((a+)+)\"}";
    let got = check(&world, &words).await;
    assert_eq!(got, (0, format!("ALLOWED by rule: {rule}\n"), slow));
    let got = check(&world, &["mcp", "jira", "delete_issue"]).await;
    assert!(
        got.0 == 1 && got.1.starts_with("DENIED: no rule allows delete_issue. Allowed: "),
        "{got:?}"
    );
    let got = check(&world, &["mcp", "jira", "get_issue", "not", "json"]).await;
    assert_eq!(got.1, "DENIED: arguments must be a JSON object\n");
    let got = check(&world, &["mcp", "jira", "get_issue", "{\"cloudId\":\"c2\"}"]).await;
    let fixed = "DENIED: the argument cloudId is fixed to \"c1\" for this target; leave it out\n";
    assert_eq!(got.1, fixed);
    let got = check(&world, &["mcp", "nope", "get_issue"]).await;
    assert_eq!(got.2, "unknown mcp target \"nope\"; known: jira\n");
    let got = check(&world, &["mcp", "jira"]).await;
    let usage = "usage: ksproxy check [--project NAME] <ssh|kube|local|http|command|es|mq|redis|pg|mysql|sqlite|oracle|mongo|kafka|cassandra|mcp|mssql> <name> <command...>\n";
    assert!(got.0 == 2 && got.2.starts_with(usage), "{got:?}");
    assert!(!world.exists("started"), "check starts no server");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_says_which_block_rule_refuses_an_mcp_call_and_warns_of_a_rule_that_never_allows() {
    let world = World::new();
    let block = json!(["delete_issue", {"tool": "add_comment", "arguments": {"issue_key": "SHOP-9"}}]);
    let allow = json!(["get_issue", "delete_issue",
        {"tool": "add_comment", "arguments": {"issue_key": "regex(SHOP-[0-9]+)"}}]);
    world.inventory(json!({"mcp": [{"name": "jm", "command": ["/bin/false"], "allow": allow, "block": block}]}));
    let dead =
        "WARNING: mcp \"jm\": allow[1]: this rule never allows anything: block[0] blocks every call it matches\n";
    let blocked = |what: &str| {
        let out = format!("DENIED: blocked for this target by the rule {what}\n");
        (1, out, dead.to_owned())
    };
    let comment = "block[1]: add_comment {\"issue_key\":\"SHOP-9\"}";
    let got = check(&world, &["mcp", "jm", "delete_issue"]).await;
    assert_eq!(got, blocked("block[0]: delete_issue"));
    let got = check(&world, &["mcp", "jm", "add_comment", "{\"issue_key\":\"SHOP-9\"}"]).await;
    assert_eq!(got, blocked(comment));
    let got = check(&world, &["mcp", "jm", "get_issue"]).await;
    assert_eq!(got.1, "ALLOWED by rule: get_issue\n");
    // A number that no f64 holds: Node reads it as Infinity, which the session gets as null and blocks. Rust says that
    // the text is not JSON (DIFFERENCES.md), so the call is refused all the same, one check earlier.
    let got = check(&world, &["mcp", "jm", "add_comment", "{\"issue_key\":1e999}"]).await;
    let out = "DENIED: arguments must be a JSON object\n".to_owned();
    assert_eq!(got, (1, out, dead.to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn check_of_a_remote_server_over_plain_http_says_the_slow_pattern_and_nothing_about_http() {
    let world = World::new();
    let slow = json!({"tool": "add_comment", "arguments": {"body": "regex((a+)+)"}});
    world.inventory(json!({"mcp": [{"name": "far", "url": "http://192.0.2.7:9/mcp",
        "allow": ["get_issue", slow]}]}));
    let got = check(&world, &["mcp", "far", "get_issue"]).await;
    let warned = format!("WARNING: mcp \"far\": allow[1].arguments.body: {SLOW}\n");
    assert_eq!(got, (0, "ALLOWED by rule: get_issue\n".to_owned(), warned));
}

// --- test/kind-live.test.js: a kind without a flag ---

fn with_live() -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(kind_of!("live", Arc::<Control>::default())));
    Arc::new(kinds)
}

fn live_world() -> World {
    let world = World::new();
    world.inventory(json!({"ssh": [web1()],
        "live": [{"name": "l1", "description": "a live box", "allow": ["ping", "read *"]}]}));
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn check_finds_a_target_of_a_kind_without_a_flag_by_the_key_of_the_kind() {
    let world = live_world();
    let run = async |words: &[&str]| {
        let mut line = vec!["check"];
        line.extend(words);
        answer(cli(&line, &world.env, with_live(), &[]).await)
    };
    assert_eq!(run(&["live", "l1", "ping"]).await, allowed("ping"));
    assert_eq!(run(&["live", "l1", "read", "x"]).await, allowed("read *"));
    let refused = run(&["live", "l1", "write", "x"]).await;
    let want = "DENIED: not on the allowlist for this target";
    assert!(refused.0 == 1 && refused.1.starts_with(want), "{refused:?}");
    let unknown = (2, String::new(), "unknown live target \"nope\"; known: l1\n".to_owned());
    assert_eq!(run(&["live", "nope", "ping"]).await, unknown);
    assert_eq!(run(&["live_call", "l1", "ping"]).await.0, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_shows_no_flag_for_a_kind_without_one_and_no_argument_reads_as_one() {
    let world = live_world();
    let env = &world.env;
    let help = cli(&["--help"], env, with_live(), &[]).await;
    let without = cli(&["--help"], env, real_kinds(), &[]).await;
    assert!(
        !help.out.contains("undefined") && !help.out.contains("--live"),
        "{}",
        help.out
    );
    assert!(help.out.contains("|cassandra|mcp|mssql|live>"), "{}", help.out);
    assert_eq!(help.out.replace("|mssql|live>", "|mssql>"), without.out);
    for (words, message) in [
        (
            &["start", "--undefined", "l1"][..],
            "unknown option for start: --undefined",
        ),
        (&["start", "--undefined=l1"], "unknown option for start: --undefined=l1"),
        (&["start", "--live", "l1"], "unknown option for start: --live"),
        (
            &["doctor", "--undefined", "l1"],
            "unknown option for doctor: --undefined",
        ),
        (&["doctor", "--live=l1"], "unknown option for doctor: --live=l1"),
        (
            &["start", "--project", "shop,ops", "--undefined", "l1"],
            "unknown option for start: --undefined",
        ),
        (
            &["start", "--project", "shop,ops", "--ssh", "web1"],
            "--ssh names targets of one project; use it with a single --project",
        ),
    ] {
        let ran = cli(words, env, with_live(), &[]).await;
        assert_eq!(ran.code, 2, "{words:?}");
        let want = format!("{message}\nUsage: ksproxy <command>");
        assert!(ran.err.starts_with(&want), "{ran:?}");
    }
}

// --- test/rules-history-start.test.js: what `log` shows of a call ---

#[tokio::test(flavor = "multi_thread")]
async fn log_shows_the_text_of_a_rule_from_the_history_and_its_place_where_there_is_none() {
    let mut world = World::new();
    world.dir("proj");
    world.inventory(json!({"local": [{"name": "infra", "cwd": world.at("proj"), "allow": ["ls ...", "cat *"]}]}));
    world.put("proj/a.txt", "x\n");
    world.env.insert("NO_COLOR".into(), "1".into());
    for written in [true, false] {
        std::fs::remove_dir_all(world.at("st")).ok();
        if !written {
            world.dir("st/logs/rules.jsonl");
        }
        let session = started(&world.env, real_kinds(), |_| {}).await;
        let ask = ksp_wire::broker::Link;
        let none = |_: &str| {};
        let kinds = real_kinds();
        let context =
            ksp_agent::tools::CallContext::new(&kinds, &ask, &world.env, &none, &ksp_wire::listen_status::key_file);
        let args = json!({"target": "infra", "command": "cat a.txt"});
        assert!(
            !ksp_agent::tools::call_tool("local_exec", &args, &context)
                .await
                .is_error
        );
        session.stop().await;
        let out = Arc::new(Keep::default());
        let mut made = host(out.clone(), Arc::default());
        made.rule_lookup = ksp_web::rules_history::rule_lookup;
        assert_eq!(run_with(vec!["log".into()], world.env.clone(), made).await, 0);
        let shown = out.text.lock().unwrap().clone();
        let rule = if written { "allow[1] cat *" } else { "allow[1]" };
        assert!(shown.contains(&format!("cat a.txt  (rule: {rule}, out ")), "{shown}");
        if written {
            let json = world.run(&["log", "--json"]).await;
            let call = json.lines().into_iter().filter_map(|line| js::parse(line).ok());
            let call = call.filter(|entry| entry["event"] == "call").collect::<Vec<_>>();
            assert!(call.len() == 1 && call[0].get("rule").is_none(), "{call:?}");
        }
    }
}

// --- test/start-sources.test.js: `doctor` with the store ---

// Linux alone: the store is one that a passphrase locks, where a Mac keeps the key in its keychain.
#[cfg(target_os = "linux")]
mod passphrase {
    use super::*;
    use crate::vault::{Drill, Vault};
    use ksp_secrets::vault_access::{LOCKED_NO_TERMINAL, Numbers, Settings, VaultAccess};

    const PASS: &str = "a-made-up-passphrase";

    fn kinds() -> Arc<Kinds> {
        let mut kinds = ksp_kinds::all();
        kinds.0.push(Arc::new(Vault(Arc::<Drill>::default())));
        Arc::new(kinds)
    }

    fn vault_world(targets: &[(&str, &str)]) -> World {
        let mut world = World::new();
        world.env.insert("NO_COLOR".into(), "1".into());
        let list: Vec<Value> = targets
            .iter()
            .map(|(name, variable)| json!({"name": name, "tokenEnv": variable, "allow": ["read *"]}))
            .collect();
        let mut inventory = json!({"vault": list});
        if targets.iter().any(|(_, variable)| *variable == "SHOP_TOKEN") {
            let command = json!({"command": ["/bin/sh", "-c", "printf good-cmd-4444"]});
            inventory["secrets"] = json!({"SHOP_TOKEN": command});
        }
        world.inventory(inventory);
        world
    }

    // The store with this value remembered.
    async fn remembered(world: &World, name: &str, value: &str) {
        let answers = [PASS, PASS].map(|answer| Typed::Text(answer.to_owned()));
        let terminal = Arc::new(StandInTerminal::new(answers));
        let settings = Settings {
            platform: "linux",
            scrypt: Numbers { n: 1024, r: 8, p: 1 },
            ..Settings::default()
        };
        let store = VaultAccess::with(world.env.clone(), terminal, settings).expect("a store");
        store.write("secret", name, &value.into()).await.expect("written");
    }

    fn items(world: &World) -> usize {
        let files = std::fs::read_dir(world.at("st/vault")).into_iter().flatten().flatten();
        files.filter(|file| file.file_name() != "key.json").count()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn doctor_uses_a_remembered_value_after_the_passphrase_and_fails_a_name_nobody_set() {
        let world = vault_world(&[
            ("s1", "CLOUDFLARE_API_TOKEN"),
            ("n1", "NOBODY_TOKEN"),
            ("k1", "SHOP_TOKEN"),
        ]);
        remembered(&world, "CLOUDFLARE_API_TOKEN", "good-stored-5555").await;
        // One passphrase and no other answer: a second question would end the run of the answers.
        let ran = cli(&["doctor"], &world.env, kinds(), &[PASS]).await;
        assert_eq!(ran.code, 1, "{ran:?}");
        assert!(has_line(&ran.out, "vlt s1 OK read 1 secret"), "{}", ran.out);
        assert!(has_line(&ran.out, "vlt n1 FAIL NOBODY_TOKEN is not set"), "{}", ran.out);
        assert!(has_line(&ran.out, "vlt k1 OK read 1 secret"), "{}", ran.out);
        for value in ["good-stored-5555", "good-cmd-4444"] {
            assert!(!format!("{}{}", ran.out, ran.err).contains(value));
        }
        assert_eq!(items(&world), 1, "doctor remembers nothing");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_a_terminal_a_passphrase_store_is_locked_and_doctor_never_makes_the_store() {
        let world = vault_world(&[("s1", "CLOUDFLARE_API_TOKEN")]);
        remembered(&world, "CLOUDFLARE_API_TOKEN", "good-stored").await;
        let out = Arc::new(Keep::default());
        let err = Arc::new(Keep::default());
        let mut made = host(out.clone(), err.clone());
        made.kinds = kinds();
        assert_eq!(run_with(vec!["doctor".into()], world.env.clone(), made).await, 1);
        let said = out.text.lock().unwrap().clone();
        assert!(has_line(&said, &format!("vlt s1 FAIL {LOCKED_NO_TERMINAL}")), "{said}");
        assert!(!err.text.lock().unwrap().contains("hidden"));

        let empty = vault_world(&[("n1", "NOBODY_TOKEN")]);
        let ran = cli(&["doctor"], &empty.env, kinds(), &[]).await;
        assert!(has_line(&ran.out, "vlt n1 FAIL NOBODY_TOKEN is not set"), "{}", ran.out);
        assert!(!empty.exists("st/vault"), "no store is made");
    }
}

// --- test/mcp-start.test.js and test/mcp-oauth-start.test.js: `doctor` ---

const SECRET: &str = "S3cr3t-mcp-doctor-value-0077";

// The built stand-in of an MCP server, beside the folder of the test programs.
fn stand_in() -> String {
    let test = std::env::current_exe().expect("this program");
    let target = test.parent().and_then(|deps| deps.parent()).expect("the target folder");
    let program = target.join("examples/mcp_doctor_stand_in");
    assert!(
        program.is_file(),
        "cargo did not build the stand-in: run the tests of the package"
    );
    program.to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_of_a_local_server_lists_its_tools_and_says_what_is_exported_and_never_calls_one() {
    let mut world = World::new();
    world.env.insert("MCP_TEST_TOKEN".into(), SECRET.into());
    world.env.insert("NO_COLOR".into(), "1".into());
    let tools = json!([
        {"name": "get_issue", "inputSchema": {"type": "object"}},
        {"name": "add_comment", "inputSchema": {"type": "object"}},
        {"name": "delete_issue", "inputSchema": {"type": "object"}},
    ]);
    let server = |name: &str, more: Value| {
        let mut options = json!({"tools": tools, "record": world.at(&format!("{name}.record")),
            "secretVar": "TOKEN_OF_SERVER"});
        for (key, value) in more.as_object().cloned().unwrap_or_default() {
            options[&key] = value;
        }
        json!({"name": name, "command": [stand_in(), js::stringify(&options)],
            "env": {"TOKEN_OF_SERVER": {"fromEnv": "MCP_TEST_TOKEN"}}, "allow": ["get_issue", "add_comment"]})
    };
    let good = server("jira", json!({"stderrText": "starting with @SECRET@\n"}));
    let failing = server("broken", json!({"stderrText": "bad @SECRET@\n", "exitAt": 1}));
    world.inventory(json!({"mcp": [good, failing]}));
    let ran = world.run(&["doctor", "--all"]).await;
    assert_eq!(ran.code, 1, "{ran:?}");
    let ok = "mcp jira OK 3 tools listed, 2 exported; the credential is checked only by a call";
    assert!(has_line(&ran.out, ok), "{}", ran.out);
    for want in [
        "mcp broken the MCP server failed: the MCP server stopped (exit 3)",
        "mcp broken stderr: bad [hidden]",
        "mcp broken FAIL the MCP server failed; its last lines are in the start terminal",
    ] {
        assert!(has_line(&ran.out, want), "{want}: {}", ran.out);
    }
    assert_eq!(ran.out.matches("3 tools listed").count(), 1, "{}", ran.out);
    assert!(!ran.out.contains(SECRET));
    assert!(!world.read("jira.record").contains("tools/call"));
}

const NOT_LOGGED_IN: &str =
    "not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs";

struct Login {
    world: World,
    auth: AuthServer,
    mcp: McpHttp,
    refused: Arc<std::sync::Mutex<Vec<String>>>,
}

async fn login_world() -> Login {
    let auth = AuthServer::new(json!({})).await;
    let tools = json!([{"name": "get_issue", "inputSchema": {"type": "object"}}]);
    let mcp = McpHttp::new(json!({"tools": tools, "oauth": {"authServer": auth.issuer}})).await;
    let refused: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let (given, not) = (auth.giver(), refused.clone());
    mcp.tokens.lock().unwrap().accept = Some(Box::new(move |token: &str| {
        given().iter().any(|one| one == token) && !not.lock().unwrap().iter().any(|one| one == token)
    }));
    let mut world = World::new();
    let stand = |name: &str| format!("{}/../secrets/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"));
    world.dir("keychain");
    for (name, value) in [
        ("KSPROXY_SECRET_TOOL", stand("fake-secret-tool.sh")),
        ("KSPROXY_SECURITY", stand("fake-security.sh")),
        ("FAKE_KEYCHAIN", world.at("keychain")),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus".to_owned()),
        ("NO_COLOR", "1".to_owned()),
    ] {
        world.env.insert(name.into(), value);
    }
    let target = json!({"name": "cloudflare", "url": mcp.url, "login": "oauth", "allow": ["get_issue"]});
    world.inventory(json!({"mcp": [target]}));
    Login {
        world,
        auth,
        mcp,
        refused,
    }
}

// The kinds, with an mcp kind whose every request goes to 127.0.0.1.
fn mcp_kinds(renew_before: Option<Duration>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.retain(|kind| kind.names().key != "mcp");
    let mut mcp = McpKind::new(Arc::new(Loopback::default()));
    if let Some(time) = renew_before {
        mcp.limits.login.renew_before = time;
    }
    kinds.0.push(Arc::new(mcp));
    Arc::new(kinds)
}

impl Login {
    async fn log_in(&self) {
        let session = started(&self.world.env, mcp_kinds(None), |host| {
            host.terminal = Some(Arc::new(crate::owner::Terminal::default()));
            host.hooks.open_browser = Some(Arc::new(|address: &str| {
                tokio::spawn(crate::owner::follow(address.to_owned()));
            }));
        })
        .await;
        session.stop().await;
    }

    async fn doctor(&self, renew_before: Option<Duration>) -> Ran {
        cli(&["doctor"], &self.world.env, mcp_kinds(renew_before), &[]).await
    }

    fn renewals(&self) -> usize {
        let got = self.auth.server.got();
        got.iter()
            .filter(|got| got.body.contains("grant_type=refresh_token"))
            .count()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_finds_a_remembered_login_ok_renews_a_due_one_and_fails_without_one() {
    let made = login_world().await;
    let none = made.doctor(None).await;
    assert_eq!(none.code, 1, "{none:?}");
    let failed = format!("mcp cloudflare FAIL {NOT_LOGGED_IN}");
    assert!(has_line(&none.out, &failed), "{}", none.out);
    let asked = made.auth.paths();
    assert!(asked.iter().all(|path| path.starts_with("/.well-known/")), "{asked:?}");

    made.log_in().await;
    let good = made.doctor(None).await;
    assert_eq!(good.code, 0, "{good:?}");
    let ok = "mcp cloudflare OK 1 tools listed, 1 exported";
    assert!(has_line(&good.out, ok), "{}", good.out);
    assert_eq!(made.renewals(), 0);
    let renewed = made.doctor(Some(Duration::from_secs(2 * 3600))).await;
    assert_eq!(renewed.code, 0, "{renewed:?}");
    assert_eq!(made.renewals(), 1);
    let authorizes = made.auth.paths().iter().filter(|path| *path == "/authorize").count();
    assert_eq!(authorizes, 1, "no browser");
    for run in [none, good, renewed] {
        assert!(!run.err.contains("paste here"), "{}", run.err);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_fails_a_renewal_that_fails_without_a_refusal_with_its_reason_and_no_browser() {
    let made = login_world().await;
    made.log_in().await;
    made.auth.set("tokenStatus", json!(503));
    let first = made.auth.given()[0].clone();
    made.refused.lock().unwrap().push(first);
    let ran = made.doctor(Some(Duration::from_secs(2 * 3600))).await;
    assert_eq!(ran.code, 1, "{ran:?}");
    let why = "the login could not be renewed: the token address answered HTTP 503";
    for status in ["SKIPPED", "FAIL"] {
        let line = format!("mcp cloudflare {status} {why}");
        assert!(has_line(&ran.out, &line), "{line}: {}{}", ran.out, ran.err);
    }
    let authorizes = made.auth.paths().iter().filter(|path| *path == "/authorize").count();
    assert_eq!(authorizes, 1, "no browser");
    assert!(made.mcp.calls().is_empty());
}

// --- test/mcp-wide.test.js: what `check`, `secrets` and `doctor` print ---

const MARKED: [(&str, &str); 2] = [
    ("TENANT_KEY", "Zk/MARKER+one\"q\""),
    ("MCP_TOKEN", "tok-MARKER-three-7f2"),
];

#[tokio::test(flavor = "multi_thread")]
async fn check_secrets_and_doctor_show_no_secret_header_or_token_of_a_remote_server() {
    let tools = json!([{"name": "echo", "inputSchema": {"type": "object"}}]);
    let server = McpHttp::new(json!({"tools": tools})).await;
    let echo = http::Server::new(|_, steps| {
        let body = format!("no server for {} {}", MARKED[0].1, MARKED[1].1);
        for step in http::reply(500, &[("content-type", "text/plain")], &body) {
            steps.send(step).ok();
        }
    })
    .await;
    let mut world = World::new();
    world.env.insert("NO_COLOR".into(), "1".into());
    for (name, value) in MARKED {
        world.env.insert(name.into(), value.into());
    }
    let headers = json!({"X-Tenant-Key": "TENANT_KEY"});
    world.inventory(json!({"mcp": [
        {"name": "wide", "url": server.url, "login": "token", "tokenEnv": "MCP_TOKEN", "allow": ["echo"],
            "secretHeaders": headers},
        {"name": "broken", "url": format!("{}/mcp", echo.base), "allow": ["echo"], "secretHeaders": headers}]}));
    let checked = world.run(&["check", "mcp", "wide", "echo"]).await;
    assert_eq!(checked.code, 0, "{checked:?}");
    let listed = world.run(&["secrets"]).await;
    let doctor = world.run(&["doctor"]).await;
    assert!(
        doctor.out.contains("wide") && doctor.out.contains("broken"),
        "{doctor:?}"
    );
    assert!(
        !server.requests().is_empty() && !echo.got().is_empty(),
        "doctor asked both"
    );
    for ran in [checked, listed, doctor] {
        let said = format!("{}{}", ran.out, ran.err);
        assert!(!said.contains("MARKER"), "{said}");
    }
}

// --- test/redis-tunnel.test.js and test/http-tunnel.test.js: `doctor` ---

// The stand-in ssh runs this for a stream: this program again, which passes the bytes to the service.
const STREAM: &str = "exec 3>&1 >/dev/null; exec \"$KSPROXY_FAKE_PROGRAM\" --exact kinds::relay_process --nocapture";

#[test]
fn relay_process() {
    let Some(port) = std::env::var("KSPROXY_FAKE_PORT")
        .ok()
        .and_then(|port| port.parse::<u16>().ok())
    else {
        return;
    };
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    let mut service = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the service");
    let mut to = service.try_clone().expect("the service");
    fn pass(from: &mut impl Read, to: &mut impl Write) {
        let mut chunk = [0_u8; 65536];
        while let Ok(size @ 1..) = from.read(&mut chunk) {
            if to.write_all(&chunk[..size]).is_err() {
                return;
            }
        }
    }
    let writer = std::thread::spawn(move || {
        // SAFETY: the standard input of this process, which nothing else of it reads.
        #[allow(unsafe_code)]
        let mut input = unsafe { std::fs::File::from_raw_fd(0) };
        pass(&mut input, &mut to);
        to.shutdown(std::net::Shutdown::Write).ok();
    });
    // SAFETY: the shell that became this process opened it, and nothing else of it uses it.
    #[allow(unsafe_code)]
    let mut output = unsafe { std::fs::File::from_raw_fd(3) };
    pass(&mut service, &mut output);
    drop(output);
    writer.join().expect("the input");
    ksp_base::started::exit(0);
}

// A world whose streams run `stream` and reach the service at `port`.
fn tunnelled(port: u16, stream: &str) -> World {
    let mut world = World::new();
    let own = std::env::current_exe().expect("this program");
    // The fake ssh of the tests of ksp-ssh, as a program.
    let source = format!("{}/../ssh/tests/common/fake-ssh.sh", env!("CARGO_MANIFEST_DIR"));
    world.put("ssh", std::fs::read(source).expect("the fake ssh"));
    world.chmod("ssh", 0o755);
    for (name, value) in [
        ("KSPROXY_SSH", world.at("ssh")),
        ("KSPROXY_FAKE_LOG", world.at("ssh.log")),
        ("KSPROXY_FAKE_STREAM", stream.to_owned()),
        ("KSPROXY_FAKE_PROGRAM", own.to_string_lossy().into_owned()),
        ("KSPROXY_FAKE_PORT", port.to_string()),
        ("NO_COLOR", "1".to_owned()),
        ("REDIS_TUNNEL_PASSWORD", "pw-T7NNEL-77aa".to_owned()),
        ("HT_TUNNEL_TOKEN", "tk-T7NNEL-41c9".to_owned()),
    ] {
        world.env.insert(name.into(), value);
    }
    world
}

const REFUSED: &str = "channel 0: open failed: connect failed: Connection refused";

fn failing() -> String {
    format!("echo '{REFUSED}' >&2; exit 255")
}

// A server of RESP that says yes to every command.
async fn resp() -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
    let port = listener.local_addr().expect("a port").port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut chunk = [0; 4096];
                while let Ok(size @ 1..) = socket.read(&mut chunk).await {
                    let ping = chunk[..size].windows(4).any(|word| word == b"PING");
                    let answer: &[u8] = if ping { b"+PONG\r\n" } else { b"+OK\r\n" };
                    if socket.write_all(answer).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_on_a_tunnelled_redis_target_passes_and_fails_with_the_layer_when_the_route_fails() {
    let port = resp().await;
    let target = json!({"name": "cache", "host": "cache.internal", "port": 6379,
        "passwordEnv": "REDIS_TUNNEL_PASSWORD", "allow": ["GET *", "PING"], "tunnel": {"host": "bastion1"}});
    let good = tunnelled(port, STREAM);
    good.project("shop", json!({"redis": [target]}));
    let ran = good.run(&["doctor", "--project", "shop", "--redis", "cache"]).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(
        ran.out.lines().any(|line| line.contains("rds") && line.contains(" OK")),
        "{}",
        ran.out
    );
    let bad = tunnelled(port, &failing());
    bad.project("shop", json!({"redis": [target]}));
    let ran = bad.run(&["doctor", "--project", "shop", "--redis", "cache"]).await;
    assert_eq!(ran.code, 1, "{ran:?}");
    let want = format!("rds cache FAIL the route failed: {REFUSED}");
    assert!(has_line(&ran.out, &want), "{}", ran.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_on_a_tunnelled_target_of_each_http_kind_passes() {
    let service = http::Server::new(|_, steps| {
        let body = "{\"status\":\"green\",\"name\":\"opsreader\"}";
        for step in http::reply(200, &[("content-type", "application/json")], body) {
            steps.send(step).ok();
        }
    })
    .await;
    let port = service.base.rsplit(':').next().and_then(|port| port.parse().ok());
    let world = tunnelled(port.expect("a port"), STREAM);
    let tunnel = json!({"host": "bastion1"});
    world.project(
        "shop",
        json!({
            "http": [{"name": "grafana", "baseUrl": "http://grafana.internal.example.com:3000/",
                "auth": {"bearerEnv": "HT_TUNNEL_TOKEN"}, "allow": ["GET /api/search"], "tunnel": tunnel}],
            "elasticsearch": [{"name": "es-logs", "url": "http://es.internal.example.com:9200",
                "allow": ["GET /_cat/..."], "tunnel": tunnel}],
            "rabbitmq": [{"name": "mq-prod", "url": "http://mq.internal.example.com:15672",
                "allow": ["GET /api/queues/..."], "tunnel": tunnel}],
        }),
    );
    let words = [
        "doctor",
        "--project",
        "shop",
        "--http",
        "grafana",
        "--es",
        "es-logs",
        "--mq",
        "mq-prod",
    ];
    let ran = world.run(&words).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    let ok = |label: &str, name: &str| {
        ran.out.lines().any(|line| {
            let words: Vec<&str> = line.split(' ').filter(|word| !word.is_empty()).collect();
            words.get(1..4) == Some(&[label, name, "OK"])
        })
    };
    assert!(
        ok("http", "grafana") && ok("es", "es-logs") && ok("mq", "mq-prod"),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("host answers"), "{}", ran.out);
    // Each target is asked twice: the trial of the tunnel, then the check.
    assert_eq!(service.got().len(), 6);
}

// --- test/mcp-direct.test.js: the listener of /p/NAME/mcp ---

async fn rpc(port: u16, token: &str, path: &str, message: Value) -> Value {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let body = js::stringify(&message);
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("the listener");
    stream.write_all(request.as_bytes()).await.expect("sent");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    js::parse(body).expect("JSON")
}

#[tokio::test(flavor = "multi_thread")]
async fn each_project_lists_and_routes_only_its_own_tools_through_the_listener() {
    let mut world = World::new();
    world.env.insert("NO_COLOR".into(), "1".into());
    let tools = json!([{"name": "get_issue", "inputSchema": {"type": "object"}}]);
    let mut sessions = Vec::new();
    for (project, target) in [("shop", "sj"), ("ops", "oj")] {
        let options = json!({"tools": tools, "record": world.at(&format!("{target}.record"))});
        let entry = json!({"name": target, "command": [stand_in(), js::stringify(&options)], "allow": ["get_issue"]});
        world.project(project, json!({"mcp": [entry]}));
        let env = ksp_base::paths::with_project(&world.env, Some(project));
        sessions.push(started(&env, real_kinds(), |_| {}).await);
    }
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = taken.local_addr().expect("a port").port();
    drop(taken);
    let out = Arc::new(Keep {
        tty: true,
        ..Keep::default()
    });
    let err = Arc::new(Keep::default());
    let signals = ProcessSignals::listen().expect("listen");
    let mut made = host(out.clone(), err.clone());
    made.signals = Some(signals.clone());
    let words = [
        "expose",
        "--all-projects",
        "--all",
        "--listen",
        &format!("127.0.0.1:{port}"),
    ]
    .map(str::to_owned);
    let env = world.env.clone();
    let exposed = tokio::spawn(async move { run_with(words.to_vec(), env, made).await });
    until("the token", || {
        assert!(!exposed.is_finished(), "{}", err.text.lock().unwrap());
        let said = out.text.lock().unwrap().clone();
        said.contains("Bearer ksp_") && said.contains("/mcp")
    })
    .await;
    let said = out.text.lock().unwrap().clone();
    let at = said.find("Bearer ksp_").expect("the token") + "Bearer ".len();
    let token = said[at..].split('"').next().unwrap_or_default().to_owned();

    let ask = async |project: &str, method: &str, params: Value| {
        let message = json!({"jsonrpc": "2.0", "id": 5, "method": method, "params": params});
        rpc(port, &token, &format!("/p/{project}/mcp"), message).await["result"].clone()
    };
    let routed = async |project: &str| {
        let listed = ask(project, "tools/list", json!({})).await;
        let tools = listed["tools"].as_array().expect("tools").clone();
        let names = tools.iter().map(|tool| js::to_text(&tool["name"]));
        names.filter(|name| name.contains("__")).collect::<Vec<_>>()
    };
    let call = async |project: &str, name: &str| {
        let params = json!({"name": name, "arguments": {}});
        js::to_text(&ask(project, "tools/call", params).await["content"][0]["text"])
    };
    // The listener cannot push a notification: it never declares listChanged.
    let hello = json!({"protocolVersion": "2025-06-18"});
    assert_eq!(
        ask("shop", "initialize", hello).await["capabilities"],
        json!({"tools": {}})
    );
    assert_eq!(routed("shop").await, ["sj__get_issue"]);
    assert_eq!(routed("ops").await, ["oj__get_issue"]);
    let called = "exit code: 0\n--- stdout ---\ncalled get_issue with {}";
    assert_eq!(call("ops", "oj__get_issue").await, called);
    assert_eq!(call("ops", "sj__get_issue").await, "unknown tool: sj__get_issue");
    assert_eq!(call("shop", "oj__get_issue").await, "unknown tool: oj__get_issue");
    assert!(!world.read("sj.record").contains("tools/call"));
    assert_eq!(world.read("oj.record").matches("\"method\":\"tools/call\"").count(), 1);
    let log = world.read("st/p/ops/logs/audit.log");
    let calls: Vec<Value> = log
        .lines()
        .filter_map(|line| js::parse(line).ok())
        .filter(|entry| entry["event"] == "call")
        .map(|e| json!([e["tool"], e["target"], e["decision"], e["from"], e["client"]]))
        .collect();
    assert_eq!(calls, [json!(["mcp_call", "oj", "allowed", "127.0.0.1", "unknown"])]);

    signals.send(Signal::Interrupt);
    assert_eq!(exposed.await.expect("no panic"), 0);
    for session in sessions {
        session.stop().await;
    }
}

// --- test/kinds-echo.test.js: the cases of the echo kind beside `start` ---

fn with_echo() -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(EchoKind));
    Arc::new(kinds)
}

#[tokio::test(flavor = "multi_thread")]
async fn check_of_echo_says_whether_a_command_would_be_allowed() {
    let world = World::new();
    world.inventory(json!({"echo": [{"name": "x", "description": "prints words", "allow": ["say *", "hello ..."]}]}));
    let checked = |words: &'static [&'static str]| cli(words, &world.env, with_echo(), &[]);
    let ran = checked(&["check", "echo", "x", "say", "hi"]).await;
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (0, "ALLOWED by rule: say *\n"),
        "{}",
        ran.err
    );
    let ran = checked(&["check", "echo", "x", "other"]).await;
    assert_eq!(ran.code, 1);
    assert!(
        ran.out.starts_with("DENIED: not on the allowlist for this target"),
        "{}",
        ran.out
    );
    let ran = checked(&["check", "echo", "nope", "say", "hi"]).await;
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (2, "unknown echo target \"nope\"; known: x\n")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_entry_of_echo_is_refused_with_a_message_that_names_it() {
    let world = World::new();
    for (echo, want) in [
        (json!([{"name": "x", "allow": "nope"}]), "echo \"x\": allow: "),
        (json!([{"name": "x", "host": "h"}]), "echo \"x\": unknown key \"host\""),
        (
            json!([{"name": "x"}, {"name": "x"}]),
            "echo \"x\": name: duplicate name",
        ),
        (json!("x"), "inventory: echo: must be an array"),
    ] {
        world.inventory(json!({ "echo": echo }));
        let ran = cli(&["check", "echo", "x", "say", "hi"], &world.env, with_echo(), &[]).await;
        assert!(ran.code != 0 && ran.out.is_empty(), "{want}: {} {}", ran.code, ran.out);
        assert!(ran.err.contains(want), "{want}: {}", ran.err);
    }
}

#[test]
fn the_sample_has_a_list_for_echo_after_the_others_and_none_for_sqlite() {
    let sample = sample_inventory(&with_echo(), &BTreeSet::new());
    let keys: Vec<&String> = sample["targets"].as_object().expect("targets").keys().collect();
    assert_eq!(
        keys,
        [
            "ssh",
            "kubernetes",
            "local",
            "http",
            "command",
            "elasticsearch",
            "rabbitmq",
            "redis",
            "postgres",
            "mysql",
            "oracle",
            "mongodb",
            "kafka",
            "cassandra",
            "mcp",
            "mssql",
            "echo"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_of_tools_ends_with_that_of_echo() {
    let world = World::new();
    let kinds = with_echo();
    let loaded = kinds.clone();
    let load = move |file: &str| {
        load_inventory(file, "ksproxy init", &loaded).map(|i| (i.kinds(&loaded), i.targets().clone()))
    };
    let project = OneProject {
        kinds: &kinds,
        link: &Link,
        env: &world.env,
        load_inventory: &load,
        stderr: &|_| {},
        key_file: &|_| None,
        only: None,
    };
    let asked = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let reply = handle_message(&asked, &project, How::default(), false)
        .await
        .expect("a reply");
    let names: Vec<&str> = reply["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(
        names,
        ["list_targets", "ssh_exec", "kubectl", "local_exec", "echo_exec"]
    );
}
