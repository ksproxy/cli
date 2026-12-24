//! `ksproxy expose` with calls of the network that a made-up session carries out: a session file of this process, and a
//! stand-in for ssh (expose-ssh.sh). Beside expose.rs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::{Env, js};
use ksp_commands::run_with;
use ksp_start::input::Input;
use ksp_start::io::{Io, Stream};
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use crate::common::{World, host};
use crate::doctor::until;
use crate::ports::free_port;

const EXPOSE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/expose-ssh.sh");
const TLS_CRT: &str = include_str!("expose-tls.crt");
const TLS_KEY: &str = include_str!("expose-tls.key");

fn ssh_target(name: &str) -> Value {
    json!({"name": name, "host": format!("{name}.example.com"), "description": "a box",
        "allow": ["uptime", "slow", "cat *"]})
}

// The default inventory with ssh web1 and db1 and the local folder infra, and staging with ssh web1.
pub(crate) fn world() -> World {
    let mut world = World::new();
    world.env.insert("KSPROXY_SSH".into(), EXPOSE_SSH.into());
    world.env.insert("NO_COLOR".into(), "1".into());
    world.put("proj/a.txt", "hello a\n");
    world.inventory(json!({
        "ssh": [ssh_target("web1"), ssh_target("db1")],
        "local": [{"name": "infra", "cwd": world.at("proj"), "description": "a repo", "allow": ["cat *"]}],
    }));
    world.project("staging", json!({"ssh": [ssh_target("web1")]}));
    world
}

// A live session of the default project, with the ssh servers and the folder of `world`.
pub(crate) fn session(world: &World) {
    let ssh = |name: &str| {
        world.put(&format!("st/s/ssh-{name}"), "");
        json!({"kind": "ssh", "name": name, "description": "a box", "allow": ["uptime", "slow", "cat *"],
            "host": format!("{name}.example.com"), "socket": world.at(&format!("st/s/ssh-{name}")), "state": "up"})
    };
    let local = json!({"kind": "local", "name": "infra", "description": "a repo", "allow": ["cat *"],
        "cwd": world.at("proj"), "path": "/usr/bin:/bin", "protected": [], "state": "up"});
    let targets = json!([ssh("web1"), ssh("db1"), local]);
    world.session("st/session", targets);
}

/// A stream that keeps what is written, and that can be closed.
#[derive(Default)]
pub(crate) struct Out {
    text: Mutex<String>,
    tty: bool,
    gone: AtomicBool,
}

impl Out {
    pub(crate) fn new(tty: bool) -> Arc<Out> {
        Arc::new(Out { tty, ..Out::default() })
    }

    pub(crate) fn get(&self) -> String {
        self.text.lock().unwrap().clone()
    }
}

impl Stream for Out {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if self.gone.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        self.text.lock().unwrap().push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        self.tty
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

struct Options {
    tty: bool,
    around: Option<Around>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            tty: true,
            around: None,
        }
    }
}

struct Served {
    out: Arc<Out>,
    err: Arc<Out>,
    signals: ProcessSignals,
    task: JoinHandle<i32>,
    port: u16,
    token: String,
}

pub(crate) fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|word| (*word).to_owned()).collect()
}

// Standard input that is no terminal and gives nothing: never that of the test run.
pub(crate) struct Around {
    pub(crate) now: Option<ksp_wire::listener_lines::Now>,
    pub(crate) warn_every: Duration,
    pub(crate) input: Option<Input>,
}

pub(crate) fn around() -> Around {
    Around {
        now: None,
        warn_every: ksp_wire::listener_lines::WARN_EVERY,
        input: None,
    }
}

// `ksproxy expose` with these words, in a task of its own.
fn start(env: &Env, args: &[&str], options: Options) -> Served {
    let (out, err) = (Out::new(options.tty), Out::new(options.tty));
    let signals = ProcessSignals::listen().unwrap();
    let mut host = host(Arc::default(), Arc::default());
    host.io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    host.signals = Some(signals.clone());
    let mut all = vec!["expose".to_owned()];
    all.extend(words(args));
    let env = env.clone();
    let around = options.around.unwrap_or_else(around);
    host.input_tty = Some(around.input.is_some());
    host.input = around.input;
    if let Some(now) = around.now {
        host.now = Some(now);
    }
    host.warn_every = around.warn_every;
    let task = tokio::spawn(async move { run_with(all, env, host).await });
    Served {
        out,
        err,
        signals,
        task,
        port: 0,
        token: String::new(),
    }
}

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..2000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

impl Served {
    // Until the lines of the token are there.
    async fn ready(&mut self) {
        let (out, err, task) = (self.out.clone(), self.err.clone(), &self.task);
        wait_for("the listener lines", || {
            let text = out.get();
            assert!(!task.is_finished(), "it ended: {text}{}", err.get());
            (text.contains("[listen] token from ") && text.matches("/mcp\n").count() > 0)
                || text.contains("\nclaude mcp add ") && text.ends_with("\"\n")
        })
        .await;
        let text = self.out.get();
        self.token = text
            .split_once("Bearer ")
            .map(|(_, rest)| rest.split('"').next().unwrap().to_owned())
            .unwrap_or_default();
    }

    async fn ended(self) -> i32 {
        tokio::time::timeout(Duration::from_secs(20), self.task)
            .await
            .expect("it ends")
            .expect("no panic")
    }

    async fn stop(self, signal: Signal) -> i32 {
        self.signals.send(signal);
        self.ended().await
    }
}

// `expose WORDS --listen 127.0.0.1:PORT`, ready.
async fn exposed_with(env: &Env, args: &[&str], options: Options) -> Served {
    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    let mut all = args.to_vec();
    all.extend(["--listen", &listen]);
    let mut served = start(env, &all, options);
    served.port = port;
    served.ready().await;
    assert_eq!(served.err.get(), "");
    served
}

async fn exposed(world: &World, args: &[&str]) -> Served {
    exposed_with(&world.env, args, Options::default()).await
}

// One POST; the status and the body. None when the connection is cut.
pub(crate) async fn post(port: u16, path: &str, token: &str, message: &Value) -> Option<(u16, String)> {
    let body = js::stringify(message);
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok()?;
    let status = answer.split(' ').nth(1)?.parse().ok()?;
    let body = answer.split_once("\r\n\r\n")?.1.to_owned();
    Some((status, body))
}

async fn ping(served: &Served, path: &str) -> u16 {
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    post(served.port, path, &served.token, &message).await.unwrap().0
}

async fn rpc(served: &Served, path: &str, method: &str, params: Value) -> Value {
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let (status, body) = post(served.port, path, &served.token, &message).await.unwrap();
    assert_eq!(status, 200, "{body}");
    js::parse(&body).unwrap()
}

async fn call(served: &Served, path: &str, tool: &str, args: Value) -> String {
    let answer = rpc(served, path, "tools/call", json!({"name": tool, "arguments": args})).await;
    answer["result"]["content"][0]["text"].as_str().unwrap().to_owned()
}

// The event and the message of each row of expose in a log.
fn rows(world: &World, log: &str) -> Vec<(String, String)> {
    let text = world.read(log);
    let entries = text.lines().map(|line| js::parse(line).unwrap());
    entries
        .filter(|entry| {
            let event = entry["event"].as_str().unwrap();
            event.starts_with("session_") && event.contains("expose")
        })
        .map(|entry| {
            let field = |name: &str| entry[name].as_str().unwrap().to_owned();
            (field("event"), field("message"))
        })
        .collect()
}

fn row(event: &str, message: String) -> (String, String) {
    (event.to_owned(), message)
}

// The lines of the counts.
fn count_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.ends_with(" target") || line.ends_with(" targets") || line.contains(" targets: "))
        .map(str::to_owned)
        .collect()
}

const LISTEN_JSON: &str = "st/listen/listen.json";
const LOG: &str = "st/logs/audit.log";
const STAGING_LOG: &str = "st/p/staging/logs/audit.log";

#[tokio::test(flavor = "multi_thread")]
async fn a_list_the_lines_the_log_rows_the_calls_and_ctrl_c() {
    let world = world();
    session(&world);
    let served = exposed(&world, &["default/local,default/ssh/db1", "staging"]).await;
    let (port, token) = (served.port, served.token.clone());
    let out = served.out.get();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[..5],
        [
            format!("[listen] listening on 127.0.0.1:{port} (http)").as_str(),
            "[listen] default: 2 of 3 targets: local/infra, ssh/db1",
            "[listen] staging: all 1 target",
            "[listen] staging is not running: its calls are refused until you start it",
            "[listen] a new token was made; it is shown only now",
        ]
    );
    assert_eq!(token.len(), 47);
    let add = |name: &str, path: &str| {
        format!(
            "claude mcp add --transport http ksproxy-{name} http://127.0.0.1:{port}{path} \
             --header \"Authorization: Bearer {token}\""
        )
    };
    assert_eq!(lines[5], add("default", "/mcp"));
    assert_eq!(lines[6], add("staging", "/p/staging/mcp"));
    assert_eq!(lines.len(), 7);
    let listening = js::parse(&world.read(LISTEN_JSON)).unwrap();
    assert_eq!(
        listening["counts"],
        json!([
            {"project": "default", "targets": "2 of 3 targets: local/infra, ssh/db1"},
            {"project": "staging", "targets": "all 1 target"},
        ])
    );
    let exposed_row = |count: &str| row("session_exposed", format!("{count} on 127.0.0.1:{port}"));
    // The rows come after the token lines.
    until("the rows", || {
        world.exists(STAGING_LOG) && !rows(&world, STAGING_LOG).is_empty()
    })
    .await;
    assert_eq!(rows(&world, LOG), [exposed_row("2 of 3 targets")]);
    assert_eq!(rows(&world, STAGING_LOG), [exposed_row("all 1 target")]);

    let cat = json!({"target": "infra", "command": "cat a.txt"});
    assert!(call(&served, "/mcp", "local_exec", cat).await.contains("hello a"));
    let uptime = |server: &str| json!({"server": server, "command": "uptime"});
    assert!(
        call(&served, "/mcp", "ssh_exec", uptime("db1"))
            .await
            .contains("ran uptime")
    );
    let staging = call(&served, "/p/staging/mcp", "ssh_exec", uptime("web1")).await;
    assert!(staging.contains("ksproxy start --project staging"), "{staging}");
    wait_for("the connected line", || {
        let out = served.out.get();
        out.lines()
            .any(|line| line.starts_with("[listen] 127.0.0.1 ") && line.ends_with(" connected"))
    })
    .await;

    assert_eq!(served.stop(Signal::Interrupt).await, 0);
    let end = row("session_unexposed", format!("no longer exposed on 127.0.0.1:{port}"));
    assert_eq!(rows(&world, LOG)[1..], *std::slice::from_ref(&end));
    assert_eq!(rows(&world, STAGING_LOG)[1..], [end]);
    assert!(!world.exists(LISTEN_JSON));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_all_serves_each_project_with_a_target_also_one_that_starts_later() {
    let world = world();
    world.project("empty", json!({}));
    let served = exposed(&world, &["--all-projects", "--all"]).await;
    let out = served.out.get();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[1..5],
        [
            "[listen] default: all 3 targets",
            "[listen] staging: all 1 target",
            "[listen] default is not running: its calls are refused until you start it",
            "[listen] staging is not running: its calls are refused until you start it",
        ]
    );
    assert_eq!(ping(&served, "/p/empty/mcp").await, 404);
    let cat = json!({"target": "infra", "command": "cat a.txt"});
    let before = call(&served, "/mcp", "local_exec", cat.clone()).await;
    assert!(before.contains("ksproxy start") || before.contains("no active session"));
    session(&world);
    assert!(
        call(&served, "/mcp", "local_exec", cat.clone())
            .await
            .contains("hello a")
    );
    std::fs::remove_file(world.at("st/session/session.json")).unwrap();
    assert!(call(&served, "/mcp", "local_exec", cat).await.contains("ksproxy start"));
    assert_eq!(served.stop(Signal::Terminate).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_standard_error_ends_it_with_1() {
    let world = world();
    session(&world);
    world.dir(LOG);
    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    let mut served = start(&world.env, &["default/local", "--listen", &listen], Options::default());
    served.ready().await;
    served.port = port;
    served.err.gone.store(true, Ordering::SeqCst);
    let cat = json!({"name": "local_exec", "arguments": {"target": "infra", "command": "cat a.txt"}});
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": cat});
    post(served.port, "/mcp", &served.token, &message).await;
    assert_eq!(served.ended().await, 1);
    assert!(!world.exists(LISTEN_JSON));
}

#[tokio::test(flavor = "multi_thread")]
async fn tls_https_and_the_key_file_is_named_in_listen_json() {
    let world = world();
    world.put("server.crt", TLS_CRT);
    world.put("server.txt", TLS_KEY);
    let (crt, key) = (world.at("server.crt"), world.at("server.txt"));
    let served = exposed(&world, &["default/local", "--tls-cert", &crt, "--tls-key", &key]).await;
    let first = format!("[listen] listening on 127.0.0.1:{} (https)\n", served.port);
    assert!(served.out.get().starts_with(&first), "{}", served.out.get());
    let listening = js::parse(&world.read(LISTEN_JSON)).unwrap();
    assert_eq!((&listening["tls"], &listening["keyFile"]), (&json!(true), &json!(key)));
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_flags_of_start_each_line_serves_and_nothing_of_the_rest() {
    let world = world();
    world.project("other", json!({"ssh": [ssh_target("web1")]}));
    session(&world);
    const PATHS: [&str; 3] = ["/mcp", "/p/staging/mcp", "/p/other/mcp"];
    let ways: &[(&[&str], &[&str], [u16; 3])] = &[
        (&["--all"], &["default: all 3 targets"], [200, 404, 404]),
        (
            &["--all-projects", "--all"],
            &["default: all 3 targets", "other: all 1 target", "staging: all 1 target"],
            [200, 200, 200],
        ),
        (
            &["--project", "default,staging", "--all"],
            &["default: all 3 targets", "staging: all 1 target"],
            [200, 200, 404],
        ),
        (
            &["--ssh", "db1", "--local", "infra"],
            &["default: 2 of 3 targets: local/infra, ssh/db1"],
            [200, 404, 404],
        ),
        (
            &["--ssh=db1, web1", "--ssh", "db1"],
            &["default: 2 of 3 targets: ssh/db1, ssh/web1"],
            [200, 404, 404],
        ),
        (
            &["--project", "staging", "--ssh", "web1"],
            &["staging: all 1 target"],
            [404, 200, 404],
        ),
        (&["--ssh", "db1", "--all"], &["default: all 3 targets"], [200, 404, 404]),
        (
            &["--project", "default", "--ssh", "db1"],
            &["default: 1 of 3 targets: ssh/db1"],
            [200, 404, 404],
        ),
    ];
    for (args, counts, statuses) in ways {
        let args = [*args, &["--new-token"]].concat();
        let served = exposed(&world, &args).await;
        let counts: Vec<String> = counts.iter().map(|count| format!("[listen] {count}")).collect();
        assert_eq!(count_lines(&served.out.get()), counts, "{args:?}");
        let mut got = [0; 3];
        for (at, path) in PATHS.iter().enumerate() {
            got[at] = ping(&served, path).await;
        }
        assert_eq!(&got, statuses, "{args:?}");
        assert_eq!(served.stop(Signal::Interrupt).await, 0);
    }
    let served = exposed(&world, &["--ssh", "db1", "--new-token"]).await;
    let uptime = |server: &str| json!({"server": server, "command": "uptime"});
    assert!(
        call(&served, "/mcp", "ssh_exec", uptime("db1"))
            .await
            .contains("ran uptime")
    );
    // A target that is not exposed is answered as one that does not exist.
    let hidden = call(&served, "/mcp", "ssh_exec", uptime("web1")).await;
    let unknown = call(&served, "/mcp", "ssh_exec", uptime("nope")).await;
    assert_eq!(hidden, unknown.replace("nope", "web1"));
    assert!(!unknown.contains("web1"), "{unknown}");
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_standard_error_ends_it_with_1_at_the_log_rows_too() {
    let world = world();
    world.dir(LOG);
    let listen = format!("127.0.0.1:{}", free_port());
    let served = start(&world.env, &["default/local", "--listen", &listen], Options::default());
    served.err.gone.store(true, Ordering::SeqCst);
    assert_eq!(served.ended().await, 1);
    assert!(!world.exists(LISTEN_JSON));
}
