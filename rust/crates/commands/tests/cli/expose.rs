//! `ksproxy expose`, from test/expose-command.test.js. The sessions are made up: a session file of this process, and a
//! stand-in for ssh (expose-ssh.sh). CASES.md says which test covers what.

use std::fs::File;
use std::io::Write as _;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::{Env, js};
use ksp_commands::expose_cli::{Around, expose};
use ksp_start::input::Input;
use ksp_start::io::{Io, Stream};
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use crate::common::{World, host, is_root};

const EXPOSE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/expose-ssh.sh");
const TLS_CRT: &str = include_str!("expose-tls.crt");
const TLS_KEY: &str = include_str!("expose-tls.key");
const NEEDS_WHAT: &str = "expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev";
const DAY: i64 = 24 * 60 * 60 * 1000;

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

pub(crate) fn free_port() -> u16 {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    taken.local_addr().unwrap().port()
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

    pub(crate) fn write_line(&self, line: &str) {
        let mut text = self.text.lock().unwrap();
        text.push_str(line);
        text.push('\n');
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
    task: JoinHandle<Result<i32, String>>,
    port: u16,
    token: String,
}

pub(crate) fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|word| (*word).to_owned()).collect()
}

// Standard input that is no terminal and gives nothing: never that of the test run.
pub(crate) fn around() -> Around {
    let null = File::open("/dev/null").unwrap();
    let fd = std::os::fd::IntoRawFd::into_raw_fd(null);
    Around {
        input: Input::from_fd(fd),
        ..Around::own()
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
    let (args, env) = (words(args), env.clone());
    let around = options.around.unwrap_or_else(around);
    let task = tokio::spawn(async move { expose(&host, &args, &env, around).await });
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
            .expect("no error")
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

// The exit code and the two streams of a run that ends by itself.
async fn ran(env: &Env, args: &[&str], tty: bool) -> (i32, String, String) {
    let served = start(env, args, Options { tty, around: None });
    let (out, err) = (served.out.clone(), served.err.clone());
    let code = served.ended().await;
    (code, out.get(), err.get())
}

// The exit code, the first line of the error, and whether the usage followed. Nothing on standard output.
async fn refused(world: &World, args: &[&str]) -> (i32, String, bool) {
    let mut all = args.to_vec();
    all.extend(["--listen", "127.0.0.1:1"]);
    let (code, out, err) = ran(&world.env, &all, true).await;
    assert_eq!(out, "", "{args:?}");
    let line = err.split('\n').next().unwrap().to_owned();
    (code, line, err.contains("Usage: ksproxy"))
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
async fn what_it_needs_and_each_word_that_cannot_be_read() {
    let world = world();
    let line = async |args: &[&str]| {
        let (code, out, err) = ran(&world.env, args, true).await;
        assert_eq!(out, "");
        (
            code,
            err.split('\n').next().unwrap().to_owned(),
            err.contains("Usage: ksproxy"),
        )
    };
    let listen = ["--listen", "127.0.0.1:1"];
    let with = |before: &[&'static str], after: &[&'static str]| [before, &listen, after].concat();
    let is = |code: i32, text: &str, usage: bool| (code, text.to_owned(), usage);
    assert_eq!(line(&[]).await, is(1, "expose needs --listen HOST:PORT", false));
    assert_eq!(line(&listen).await, is(1, NEEDS_WHAT, false));
    assert_eq!(
        line(&with(&["--all", "staging"], &[])).await,
        is(2, "a list and --all cannot be given together", true)
    );
    assert_eq!(
        line(&with(&["staging/dns"], &[])).await,
        is(2, "staging/dns: dns is no kind of target", true)
    );
    assert_eq!(
        line(&with(&["--view"], &[])).await,
        is(2, "unknown option for expose: --view", true)
    );
    assert_eq!(
        line(&["--all", "--listen"]).await,
        is(2, "--listen needs HOST:PORT", true)
    );
    assert_eq!(
        line(&["--all", "--listen=", "--new-token"]).await,
        is(2, "--listen needs HOST:PORT", true)
    );
    assert_eq!(
        line(&with(&["--all"], &["--tls-cert", "c"])).await,
        is(2, "--tls-cert and --tls-key go together", true)
    );
    assert_eq!(
        line(&with(&["--all"], &["--tls-key=a", "--tls-key=b"])).await,
        is(2, "--tls-key given twice", true)
    );
    assert_eq!(
        line(&with(&["nope"], &[])).await,
        is(1, "nope: there is no project nope", false)
    );
    assert_eq!(
        line(&with(&["staging/local"], &[])).await,
        is(1, "staging/local: the project staging has no local target", false)
    );
    assert_eq!(
        line(&["--all", "--listen=web1:1"]).await,
        is(
            1,
            "--listen: HOST must be an IP address, IPv6 in brackets; a name is not accepted",
            false
        )
    );
    assert_eq!(
        line(&with(&["staging/ssh/\u{1b}[31m"], &[])).await.1,
        "staging/ssh/\\u001b[31m: write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME"
    );
    assert!(!world.exists(LISTEN_JSON));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_that_does_not_load_none_at_all_nothing_to_serve_and_an_old_default() {
    let world = world();
    world.project("broken", json!({"ssh": 5}));
    for args in [
        &["--all-projects", "--all"][..],
        &["--project", "broken", "--all"],
        &["--project", "broken", "--ssh", "web1"],
        &["broken"],
    ] {
        let (code, line, _) = refused(&world, args).await;
        assert_eq!(code, 1, "{args:?}");
        assert!(line.starts_with("[broken] "), "{args:?}: {line}");
    }
    std::fs::remove_dir_all(world.at("cfg/projects")).unwrap();
    world.put("cfg/inventory.json", "{}");
    let is = |code: i32, text: &str| (code, text.to_owned(), false);
    assert_eq!(
        refused(&world, &["--all-projects", "--all"]).await,
        is(1, "no project has anything to open")
    );
    assert_eq!(
        refused(&world, &["--all"]).await,
        is(1, "default: the project default has no target")
    );
    world.project("default", json!({"ssh": [ssh_target("web1")]}));
    for args in [
        &["--all-projects", "--all"][..],
        &["--project", "default", "--all"],
        &["--project=default", "--ssh", "web1"],
        &["default/ssh"],
    ] {
        let (code, line, _) = refused(&world, args).await;
        assert_eq!(code, 2, "{args:?}");
        assert!(line.contains("an old project named default is still here"), "{line}");
    }
    if !is_root() {
        world.chmod("cfg/projects", 0o000);
        for args in [&["--all"][..], &["--all-projects", "--all"]] {
            let line = refused(&world, args).await.1;
            assert!(
                line.starts_with("cannot read ") && line.contains("projects: "),
                "{line}"
            );
        }
        world.chmod("cfg/projects", 0o700);
    }
    std::fs::remove_dir_all(world.at("cfg/projects")).unwrap();
    world.put("cfg/inventory.json", "no json");
    assert!(refused(&world, &["default"]).await.1.starts_with("[default] "));
    std::fs::remove_file(world.at("cfg/inventory.json")).unwrap();
    assert_eq!(
        refused(&world, &["--all-projects", "--all"]).await,
        is(1, "no inventory \u{2014} run: ksproxy init")
    );
    let missing = format!(
        "inventory not found: {}; run: ksproxy init",
        world.at("cfg/inventory.json")
    );
    assert_eq!(refused(&world, &["--all"]).await, is(1, &missing));
}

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
async fn a_token_that_is_there_a_typed_new_token_and_none_without_a_terminal() {
    let world = world();
    let listen = format!("127.0.0.1:{}", free_port());
    let (code, out, err) = ran(&world.env, &["--all", "--listen", &listen], false).await;
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (
            1,
            "",
            "a new token is shown only on a terminal: run this expose once with its output on a terminal\n"
        )
    );
    let first = exposed(&world, &["staging"]).await;
    let first_token = first.token.clone();
    assert_eq!(first.stop(Signal::Interrupt).await, 0);

    let again = exposed_with(
        &world.env,
        &["staging"],
        Options {
            tty: false,
            around: None,
        },
    )
    .await;
    let out = again.out.get();
    let lines: Vec<&str> = out.lines().collect();
    let dates = lines
        .iter()
        .find_map(|line| line.strip_prefix("[listen] token from "))
        .unwrap();
    assert_eq!((dates.len(), &dates[10..20]), (30, ", expires "), "{dates}");
    let url = format!("[listen] staging: http://127.0.0.1:{}/p/staging/mcp", again.port);
    assert_eq!(*lines.last().unwrap(), url);
    assert_eq!(again.stop(Signal::HangUp).await, 0);

    // A terminal that the owner types into.
    let (mut screen, side) = pty();
    let typed = exposed_with(
        &world.env,
        &["staging", "--new-token"],
        Options {
            tty: true,
            around: Some(Around {
                input: Input::from_fd(side.as_raw_fd()),
                ..Around::own()
            }),
        },
    )
    .await;
    assert_ne!(typed.token, first_token);
    screen.write_all(b"new-token\n").unwrap();
    wait_for("the second token", || {
        typed.out.get().matches("a new token was made").count() == 2
    })
    .await;
    screen.write_all(b"\nhello\n").unwrap();
    wait_for("the hint", || {
        typed
            .out
            .get()
            .contains("[listen] type new-token to replace the token\n")
    })
    .await;
    assert_eq!(typed.stop(Signal::Interrupt).await, 0);
    drop(side);

    // The token is revoked between the check before it listens and the token lines: none is made without a terminal.
    let calls = Arc::new(AtomicI64::new(0));
    let env = world.env.clone();
    let now = Arc::new(move || {
        let now = ksp_base::time::now_ms();
        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
            ksp_wire::token::revoke_token(&env, now).unwrap();
        }
        now
    });
    let listen = format!("127.0.0.1:{}", free_port());
    let piped = start(
        &world.env,
        &["staging", "--listen", &listen],
        Options {
            tty: false,
            around: Some(Around { now, ..around() }),
        },
    );
    let err = piped.err.clone();
    assert_eq!(piped.ended().await, 1);
    assert_eq!(err.get(), "[listen] a new token is shown only on a terminal\n");
    assert!(!world.exists(LISTEN_JSON));
}

// A terminal: what is written to the first is typed into the second.
fn pty() -> (File, OwnedFd) {
    let (mut own, mut other) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
    #[allow(unsafe_code)]
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
    assert_eq!(failed, 0, "a terminal");
    // SAFETY: both are new descriptors that nothing else owns.
    #[allow(unsafe_code)]
    unsafe {
        (File::from_raw_fd(own), OwnedFd::from_raw_fd(other))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_is_taken_a_second_expose_and_a_log_that_cannot_be_written() {
    let world = world();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let listen = taken.local_addr().unwrap().to_string();
    let (code, out, err) = ran(&world.env, &["staging", "--listen", &listen], true).await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(
        err.starts_with("[listen] cannot listen: ") && err.contains("EADDRINUSE"),
        "{err}"
    );
    assert!(!world.exists(LISTEN_JSON));

    world.dir(STAGING_LOG);
    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    let mut served = start(&world.env, &["staging", "--listen", &listen], Options::default());
    served.ready().await;
    let said = served.err.get();
    assert!(said.starts_with("ksproxy: could not write audit log: "), "{said}");
    let other = format!("127.0.0.1:{}", free_port());
    let (code, _, err) = ran(&world.env, &["staging", "--listen", &other], true).await;
    let pid = std::process::id();
    assert_eq!(
        (code, err),
        (1, format!("another ksproxy expose is listening (pid {pid})\n"))
    );
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_output_ends_it_with_1() {
    let world = world();
    let served = exposed(&world, &["default/ssh"]).await;
    served.out.gone.store(true, Ordering::SeqCst);
    // The line of the first message of an address is the next write.
    assert_eq!(ping(&served, "/mcp").await, 200);
    assert_eq!(served.ended().await, 1);
    assert!(!world.exists(LISTEN_JSON));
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
async fn all_projects_all_lists_the_tools_of_ksproxy_mcp_whatever_the_file_says_by_now() {
    let world = world();
    session(&world);
    let served = exposed(&world, &["--all-projects", "--all"]).await;
    let tools = async || {
        let answer = rpc(&served, "/mcp", "tools/list", json!({})).await;
        let tools = answer["result"]["tools"].as_array().unwrap().clone();
        tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let all = tools().await;
    assert!(all.iter().any(|name| name == "ssh_exec") && all.iter().any(|name| name == "local_exec"));
    let file = world.at("cfg/inventory.json");
    // The session still has its ssh targets when they are taken out of the file.
    let mut inventory = js::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    inventory["ssh"] = json!([]);
    world.inventory(inventory);
    assert_eq!(tools().await, all);
    // A file that cannot be read: every tool is listed, as for a local agent.
    std::fs::write(&file, "no json").unwrap();
    let unreadable = tools().await;
    assert!(unreadable.len() >= all.len(), "{unreadable:?}");
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_check_before_it_listens_and_the_token_stays_as_it_is() {
    let world = world();
    let at = format!("127.0.0.1:{}", free_port());
    ksp_wire::token::new_token(&world.env, ksp_base::time::now_ms()).unwrap();
    let token = world.read("st/listen/token.json");
    world.put("cert.pem", "not checked here");
    let cert = world.at("cert.pem");
    let check = async |args: &[&str], tty: bool| {
        let all = [&["--all", "--listen", at.as_str()][..], args].concat();
        let (code, out, err) = ran(&world.env, &all, tty).await;
        assert_eq!((code, out.as_str()), (1, ""), "{args:?}: {err}");
        err
    };
    assert_eq!(
        check(&["--listen", "192.0.2.10:7443"], true).await,
        "--listen: 192.0.2.10 is not a loopback or private address of this machine\n"
    );
    let (gone, other) = (format!("{cert}x"), format!("{cert}y"));
    assert_eq!(
        check(&["--tls-cert", &gone, "--tls-key", &cert], true).await,
        format!("--tls-cert: cannot read {gone}\n")
    );
    assert_eq!(
        check(&["--tls-cert", &cert, "--tls-key", &other], true).await,
        format!("--tls-key: cannot read {other}\n")
    );
    let err = check(&["--tls-cert", &cert, "--tls-key", &cert], true).await;
    assert!(
        err.starts_with("--tls-cert and --tls-key cannot be used together: "),
        "{err}"
    );
    // Another live listener: refused also with --new-token, so its token stays as it is.
    let parent = std::os::unix::process::parent_id();
    world.put(LISTEN_JSON, js::stringify(&json!({"version": 1, "pid": parent})));
    for extra in [&[][..], &["--new-token"]] {
        assert_eq!(
            check(extra, true).await,
            format!("another ksproxy expose is listening (pid {parent})\n")
        );
    }
    std::fs::remove_file(world.at(LISTEN_JSON)).unwrap();
    assert_eq!(world.read("st/listen/token.json"), token);
    world.put("st/listen/token.json", "not a token file");
    assert_eq!(
        check(&[], true).await,
        format!(
            "cannot read {}: run expose with --new-token to replace it\n",
            world.at("st/listen/token.json")
        )
    );
    assert_eq!(
        check(&["--new-token"], false).await,
        "a new token is shown only on a terminal: run this expose once with its output on a terminal\n"
    );
    // An unreadable token is replaced with --new-token.
    let served = exposed(&world, &["staging", "--new-token"]).await;
    assert!(!served.token.is_empty());
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_cannot_be_made_once_it_listens_closes_the_listener() {
    let world = world();
    // A folder where token.json goes: listen.json can still be claimed, so the listener starts.
    world.dir("st/listen/token.json");
    let listen = format!("127.0.0.1:{}", free_port());
    let (code, out, err) = ran(&world.env, &["staging", "--listen", &listen, "--new-token"], true).await;
    assert_eq!(code, 1);
    assert!(out.starts_with("[listen] listening on "), "{out}");
    assert!(err.starts_with("[listen] cannot listen: "), "{err}");
    assert!(!world.exists(LISTEN_JSON));
    assert!(!world.exists(STAGING_LOG), "no row says that anything was exposed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_expiry_warning_at_the_start_and_on_each_tick() {
    let world = world();
    ksp_wire::token::new_token(&world.env, ksp_base::time::now_ms() - 350 * DAY).unwrap();
    let served = exposed_with(
        &world.env,
        &["staging"],
        Options {
            tty: true,
            around: Some(Around {
                warn_every: Duration::from_millis(20),
                ..around()
            }),
        },
    )
    .await;
    wait_for("three warnings", || {
        let out = served.out.get();
        let warned = |line: &str| {
            line.starts_with("[listen] the token expires on ") && line.ends_with("; type new-token to replace it")
        };
        out.lines().filter(|line| warned(line)).count() >= 3
    })
    .await;
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_flags_of_start_that_are_not_enough_or_that_do_not_go_together() {
    let world = world();
    let needs = (1, NEEDS_WHAT.to_owned(), false);
    for args in [
        &["--project", "staging"][..],
        &["--project=default,staging"],
        &["--all-projects"],
    ] {
        assert_eq!(refused(&world, args).await, needs, "{args:?}");
    }
    let beside: &[(&[&str], &str)] = &[
        (&["staging", "--all"], "--all"),
        (&["--all-projects", "--all", "staging"], "--all-projects"),
        (&["staging", "--all-projects"], "--all-projects"),
        (&["--project", "staging", "default"], "--project"),
        (&["--project=staging", "default", "--all"], "--project"),
        (&["--ssh", "web1", "staging"], "--ssh"),
        (&["staging", "--local=infra", "--all"], "--local"),
        (&["staging", "--ssh=", "--all"], "--ssh"),
    ];
    for (args, flag) in beside {
        let line = format!("a list and {flag} cannot be given together");
        assert_eq!(refused(&world, args).await, (2, line, true), "{args:?}");
    }
    let one: &[(&[&str], &str)] = &[
        (&["--project", "default,staging", "--ssh", "web1"], "ssh"),
        (&["--all-projects", "--ssh", "web1", "--all"], "ssh"),
        (&["--local", "infra", "--all-projects"], "local"),
    ];
    for (args, flag) in one {
        let line = format!("--{flag} names targets of one project; use it with a single --project");
        assert_eq!(refused(&world, args).await, (2, line, true), "{args:?}");
    }
    let usage: &[(&[&str], &str)] = &[
        (
            &["--project", "staging", "--all-projects"],
            "--all-projects and --project cannot be given together",
        ),
        (&["--all-projects", "--all-projects"], "--all-projects given twice"),
        (&["--project", "staging", "--project=staging"], "--project given twice"),
        (
            &["--project", "staging,staging", "--all"],
            "--project names staging twice",
        ),
        (
            &["--project", "Shop", "--all"],
            "--project: a project name is 1 to 24 characters: lower-case letters, digits, \"-\" and \"_\", starting with a letter or a digit",
        ),
        (&["--all", "--project="], "--project needs a project name"),
    ];
    for (args, line) in usage {
        assert_eq!(refused(&world, args).await, (2, (*line).to_owned(), true), "{args:?}");
    }
    let (code, _, err) = ran(&world.env, &["--listen", "127.0.0.1:1", "--ssh"], true).await;
    assert_eq!(
        (code, err.lines().next().unwrap()),
        (2, "--ssh needs a comma-separated list of names")
    );
    for flag in [
        "--portforward",
        "--extra-ca-file",
        "-i",
        "--view",
        "-v",
        "--log-format",
        "--interactive",
        "--verbose",
        "--sqlite",
        "--mcp",
    ] {
        let line = format!("unknown option for expose: {flag}");
        assert_eq!(refused(&world, &["--all", flag]).await, (2, line, true), "{flag}");
    }
    assert!(!world.exists(LISTEN_JSON));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_or_a_project_that_does_not_exist_is_said_as_start_says_it() {
    let world = world();
    let said = async |args: &[&str]| {
        let all = [args, &["--listen", "127.0.0.1:1"]].concat();
        let (code, out, err) = ran(&world.env, &all, true).await;
        assert_eq!(out, "", "{args:?}");
        (code, err)
    };
    let is = |text: &str| (1, format!("{text}\n"));
    let ssh = is("unknown ssh target \"nope\"; known ssh targets: web1, db1");
    assert_eq!(said(&["--ssh", "nope"]).await, ssh);
    assert_eq!(said(&["--local", "infra", "--ssh", "web1,nope"]).await, ssh);
    assert_eq!(
        said(&["--project", "staging", "--local", "infra"]).await,
        is("unknown local target \"infra\"; known local targets: none")
    );
    assert_eq!(said(&["--ssh="]).await, is("nothing selected"));
    let missing = world.at("cfg/projects/nope.json");
    let gone = is(&format!(
        "inventory not found: {missing}; run: ksproxy init --project nope"
    ));
    assert_eq!(said(&["--project", "nope", "--all"]).await, gone);
    assert_eq!(said(&["--project", "nope", "--ssh", "web1"]).await, gone);
    assert_eq!(said(&["--project", "staging,nope", "--all"]).await, gone);
    world.project("empty", json!({}));
    assert_eq!(
        said(&["--project", "empty", "--all"]).await,
        is("empty: the project empty has no target")
    );
    assert!(!world.exists(LISTEN_JSON));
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
async fn all_and_a_kind_flag_without_project_serve_the_default_beside_an_old_project_of_that_name() {
    let world = world();
    world.project("default", json!({"ssh": [ssh_target("old1")]}));
    for (args, count) in [
        (&["--all"][..], "all 3 targets"),
        (&["--ssh", "db1"], "1 of 3 targets: ssh/db1"),
    ] {
        let args = [args, &["--new-token"]].concat();
        let served = exposed(&world, &args).await;
        let line = format!("[listen] default: {count}\n");
        assert!(served.out.get().contains(&line), "{}", served.out.get());
        assert_eq!(served.stop(Signal::Interrupt).await, 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_of_projects_leaves_out_those_without_a_target_and_says_so_when_none_is_left() {
    let world = world();
    let port = json!({"name": "db", "host": "bastion1.example.com", "to": "192.0.2.20:5432", "localPort": 15432});
    world.project("ports", json!({"portforwards": {"ssh": [port], "kubernetes": []}}));
    world.project("empty", json!({}));
    assert_eq!(
        refused(&world, &["--project", "ports,empty", "--all"]).await,
        (1, "ports: the project ports has no target".to_owned(), false)
    );
    let args = ["--project", "default,ports,empty,staging", "--all", "--new-token"];
    let served = exposed(&world, &args).await;
    assert_eq!(
        count_lines(&served.out.get()),
        ["[listen] default: all 3 targets", "[listen] staging: all 1 target"]
    );
    assert!(!served.out.get().contains("] ports") && !served.out.get().contains("] empty"));
    assert!(!world.exists("st/p/ports/logs/audit.log"));
    assert_eq!(ping(&served, "/p/ports/mcp").await, 404);
    assert_eq!(served.stop(Signal::Interrupt).await, 0);
}
