//! test/expose-command.test.js. The listener itself and its lines are the part wire, the list of what is exposed the
//! part agent; here the command: its words, what it needs, what it serves, its log rows and its end. A call that a
//! running start carries out is a "Root" case.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::js;
use ksp_commands::{Host, run_with};
use ksp_start::input::Input;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_wire::token::{new_token, revoke_token, token_path};
use serde_json::{Value, json};

use crate::common::{Keep, Ran, World, host, is_root};
use crate::doctor::until;
use crate::vault::lock;

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn ssh_target(name: &str) -> Value {
    json!({"name": name, "host": format!("{name}.example.com"), "description": "a box", "allow": ["uptime", "slow", "cat *"]})
}

// The default inventory with ssh web1 and db1 and the local folder infra, and staging with ssh web1.
struct Bench {
    world: World,
    port: u16,
}

impl std::ops::Deref for Bench {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

fn now_ms() -> i64 {
    ksp_base::time::now_ms()
}

impl Bench {
    fn new() -> Bench {
        let mut world = World::new();
        world.env.insert("NO_COLOR".into(), "1".into());
        world.dir("work");
        world.put("work/a.txt", "hello a\n");
        world.inventory(json!({
            "ssh": [ssh_target("web1"), ssh_target("db1")],
            "local": [{"name": "infra", "cwd": world.at("work"), "allow": ["cat *"]}],
        }));
        world.project("staging", json!({"ssh": [ssh_target("web1")]}));
        Bench {
            world,
            port: free_port(),
        }
    }

    fn listen(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    // A run that ends by itself.
    async fn refused_on(&self, args: &[&str], tty: bool) -> Ran {
        let run = self.start_on(args, Set { tty, ..Set::default() });
        run.end().await
    }

    async fn refused(&self, args: &[&str]) -> Ran {
        self.refused_on(args, true).await
    }

    fn start_on(&self, args: &[&str], set: Set) -> Run {
        let out = Arc::new(Output {
            tty: set.tty,
            ..Output::default()
        });
        let err = Arc::new(Keep::default());
        let signals = ProcessSignals::listen().unwrap();
        let mut made: Host = host(Arc::default(), err.clone());
        made.io.stdout = out.clone();
        made.signals = Some(signals.clone());
        made.input_tty = Some(set.input.is_some());
        made.input = set.input;
        if let Some(now) = set.now {
            made.now = Some(now);
        }
        if let Some(every) = set.warn_every {
            made.warn_every = every;
        }
        let mut words = vec!["expose".to_owned()];
        words.extend(args.iter().map(|word| (*word).to_owned()));
        let env = self.env.clone();
        let done = tokio::spawn(async move { run_with(words, env, made).await });
        Run {
            signals,
            out,
            err,
            done,
        }
    }

    // `ksproxy expose WORDS --listen`, once its lines are there.
    async fn expose(&self, words: &[&str]) -> Run {
        self.expose_on(
            words,
            Set {
                tty: true,
                ..Set::default()
            },
        )
        .await
    }

    async fn expose_on(&self, words: &[&str], set: Set) -> Run {
        let listen = self.listen();
        let mut args = words.to_vec();
        args.extend(["--listen", listen.as_str()]);
        let run = self.start_on(&args, set);
        until("the listener lines", || {
            assert_eq!(run.err(), "");
            let out = run.out();
            let told = out.contains("] token from ") && out.contains("/mcp\n");
            told || out.contains("a new token was made; it is shown only now\nclaude")
        })
        .await;
        run
    }

    // The entries of the log of a project (`p/NAME/` or none) about the listener: event and message.
    fn exposure(&self, folder: &str) -> Vec<(String, String)> {
        let log = std::fs::read_to_string(self.at(&format!("st/{folder}logs/audit.log"))).unwrap_or_default();
        log.lines()
            .map(|line| js::parse(line).unwrap())
            .filter(|entry| entry["event"].as_str().is_some_and(|event| event.contains("expose")))
            .map(|entry| {
                (
                    entry["event"].as_str().unwrap().to_owned(),
                    entry["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }
}

#[derive(Default)]
struct Set {
    tty: bool,
    input: Option<Input>,
    now: Option<ksp_wire::listener_lines::Now>,
    warn_every: Option<Duration>,
}

#[derive(Default)]
struct Output {
    text: Mutex<String>,
    tty: bool,
    closed: std::sync::atomic::AtomicBool,
}

impl Stream for Output {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        lock(&self.text).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        self.tty
    }
    fn columns(&self) -> Option<u64> {
        self.tty.then_some(240)
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

struct Run {
    signals: ProcessSignals,
    out: Arc<Output>,
    err: Arc<Keep>,
    done: tokio::task::JoinHandle<i32>,
}

impl Run {
    fn out(&self) -> String {
        lock(&self.out.text).clone()
    }

    fn err(&self) -> String {
        lock(&self.err.text).clone()
    }

    fn token(&self) -> String {
        let out = self.out();
        let at = out.find("Bearer ksp_").expect(&out);
        out[at + 7..].split('"').next().unwrap().to_owned()
    }

    async fn end(self) -> Ran {
        until("the run to end", || self.done.is_finished()).await;
        let (out, err) = (self.out(), self.err());
        Ran {
            code: self.done.await.unwrap(),
            out,
            err,
        }
    }

    async fn stop(self) -> i32 {
        self.signals.send(Signal::Interrupt);
        self.end().await.code
    }
}

// One request to the listener: the status and the body.
pub(crate) async fn rpc(port: u16, token: &str, target: &str, message: Value) -> (u16, String) {
    let body = js::stringify(&message);
    let request = format!(
        "POST {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let answer = tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).ok();
        answer
    })
    .await
    .unwrap();
    let status = answer
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or(0);
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body).to_owned();
    (status, body)
}

fn ping() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})
}

async fn call(port: u16, token: &str, target: &str, tool: &str, args: Value) -> String {
    let message =
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    let (status, body) = rpc(port, token, target, message).await;
    assert_eq!(status, 200, "{body}");
    js::to_text(&js::parse(&body).unwrap()["result"]["content"][0]["text"])
}

const LISTEN: [&str; 2] = ["--listen", "127.0.0.1:1"];
const NEEDS_WHAT: &str = "expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev";

// The exit code, the first line on standard error and whether the usage followed, of an expose that is refused.
async fn refusal(w: &Bench, args: &[&str]) -> (i32, String, bool) {
    let mut words = args.to_vec();
    words.extend(LISTEN);
    let r = w.refused(&words).await;
    assert_eq!(r.out, "", "{args:?}");
    let first = r.err.split('\n').next().unwrap_or_default().to_owned();
    (r.code, first, r.err.contains("Usage: ksproxy"))
}

#[tokio::test(flavor = "multi_thread")]
async fn what_expose_needs_and_each_word_that_cannot_be_read_before_anything_listens() {
    let w = Bench::new();
    let r = w.refused(&[]).await;
    assert_eq!((r.code, r.err.as_str()), (1, "expose needs --listen HOST:PORT\n"));
    assert_eq!(refusal(&w, &[]).await, (1, NEEDS_WHAT.to_owned(), false));
    let cases: &[(&[&str], i32, &str)] = &[
        (&["--all", "staging"], 2, "a list and --all cannot be given together"),
        (&["staging/dns"], 2, "staging/dns: dns is no kind of target"),
        (&["--view"], 2, "unknown option for expose: --view"),
        (&["--all", "--tls-cert", "c"], 2, "--tls-cert and --tls-key go together"),
        (&["--all", "--tls-key=a", "--tls-key=b"], 2, "--tls-key given twice"),
        (&["nope"], 1, "nope: there is no project nope"),
        (
            &["staging/local"],
            1,
            "staging/local: the project staging has no local target",
        ),
        (
            &["--all", "--listen=web1:1"],
            1,
            "--listen: HOST must be an IP address, IPv6 in brackets; a name is not accepted",
        ),
    ];
    for (args, code, line) in cases {
        assert_eq!(
            refusal(&w, args).await,
            (*code, (*line).to_owned(), *code == 2),
            "{args:?}"
        );
    }
    let r = w.refused(&["--all", "--listen"]).await;
    assert!(
        r.code == 2 && r.err.starts_with("--listen needs HOST:PORT\n"),
        "{}",
        r.err
    );
    let r = w.refused(&["--all", "--listen=", "--new-token"]).await;
    assert!(
        r.code == 2 && r.err.starts_with("--listen needs HOST:PORT\n"),
        "{}",
        r.err
    );
    assert_eq!(
        refusal(&w, &["staging/ssh/\u{1b}[31m"]).await.1,
        "staging/ssh/\\u001b[31m: write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME"
    );
    assert!(!w.exists("st/listen/listen.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_that_does_not_load_no_inventory_nothing_to_serve_and_an_old_project_named_default() {
    let w = Bench::new();
    w.project("broken", json!({"ssh": 5}));
    for words in [
        &["--all-projects", "--all"][..],
        &["--project", "broken", "--all"],
        &["--project", "broken", "--ssh", "web1"],
        &["broken"],
    ] {
        let (code, line, _) = refusal(&w, words).await;
        assert!(code == 1 && line.starts_with("[broken] "), "{words:?}: {line}");
    }
    std::fs::remove_dir_all(w.at("cfg/projects")).unwrap();
    w.put("cfg/inventory.json", "{}");
    let all = ["--all-projects", "--all"];
    assert_eq!(
        refusal(&w, &all).await,
        (1, "no project has anything to open".to_owned(), false)
    );
    assert_eq!(
        refusal(&w, &["--all"]).await,
        (1, "default: the project default has no target".to_owned(), false)
    );
    w.project("default", json!({"ssh": [ssh_target("web1")]}));
    for words in [
        &all[..],
        &["--project", "default", "--all"],
        &["--project=default", "--ssh", "web1"],
        &["default/ssh"],
    ] {
        let (code, line, _) = refusal(&w, words).await;
        assert!(
            code == 2 && line.contains("an old project named default is still here"),
            "{line}"
        );
    }
    if !is_root() {
        w.chmod("cfg/projects", 0o000);
        for words in [&["--all"][..], &all] {
            let (_, line, _) = refusal(&w, words).await;
            assert!(
                line.starts_with("cannot read ") && line.contains("projects: "),
                "{line}"
            );
        }
        w.chmod("cfg/projects", 0o700);
    }
    std::fs::remove_dir_all(w.at("cfg/projects")).unwrap();
    w.put("cfg/inventory.json", "no json");
    let (_, line, _) = refusal(&w, &["default"]).await;
    assert!(line.starts_with("[default] "), "{line}");
    std::fs::remove_file(w.at("cfg/inventory.json")).unwrap();
    assert_eq!(
        refusal(&w, &all).await,
        (1, "no inventory — run: ksproxy init".to_owned(), false)
    );
    assert_eq!(
        refusal(&w, &["--all"]).await,
        (
            1,
            format!("inventory not found: {}; run: ksproxy init", w.at("cfg/inventory.json")),
            false
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_gives_the_preview_the_counts_and_the_log_rows_and_ends_at_ctrl_c() {
    let w = Bench::new();
    let run = w.expose(&["default/local,default/ssh/db1", "staging"]).await;
    let out = run.out();
    let lines: Vec<&str> = out.split('\n').collect();
    let port = w.port;
    assert_eq!(
        lines[..6],
        [
            format!("[listen] listening on 127.0.0.1:{port} (http)"),
            "[listen] default: 2 of 3 targets: local/infra, ssh/db1".to_owned(),
            "[listen] staging: all 1 target".to_owned(),
            "[listen] default is not running: its calls are refused until you start it".to_owned(),
            "[listen] staging is not running: its calls are refused until you start it".to_owned(),
            "[listen] a new token was made; it is shown only now".to_owned(),
        ]
    );
    let token = run.token();
    let added = |name: &str, path: &str| {
        format!(
            "claude mcp add --transport http ksproxy-{name} http://127.0.0.1:{port}{path} --header \"Authorization: Bearer {token}\""
        )
    };
    assert_eq!(
        lines[6..8],
        [added("default", "/mcp"), added("staging", "/p/staging/mcp")]
    );
    let record = js::parse(&w.read("st/listen/listen.json")).unwrap();
    assert_eq!(
        record["counts"],
        json!([
            {"project": "default", "targets": "2 of 3 targets: local/infra, ssh/db1"},
            {"project": "staging", "targets": "all 1 target"},
        ])
    );
    let exposed = |count: &str| vec![("session_exposed".to_owned(), format!("{count} on 127.0.0.1:{port}"))];
    // The rows come after the token lines.
    until("the rows", || !w.exposure("p/staging/").is_empty()).await;
    assert_eq!(w.exposure(""), exposed("2 of 3 targets"));
    assert_eq!(w.exposure("p/staging/"), exposed("all 1 target"));
    let answered = call(
        port,
        &token,
        "/p/staging/mcp",
        "ssh_exec",
        json!({"server": "web1", "command": "uptime"}),
    )
    .await;
    assert!(answered.contains("ksproxy start --project staging"), "{answered}");
    until("the connected line", || {
        run.out()
            .lines()
            .any(|line| line.starts_with("[listen] 127.0.0.1 ") && line.ends_with(" connected"))
    })
    .await;
    assert_eq!(run.stop().await, 0);
    assert_eq!(
        w.exposure("")[1..],
        [(
            "session_unexposed".to_owned(),
            format!("no longer exposed on 127.0.0.1:{port}")
        )]
    );
    assert_eq!(w.exposure("p/staging/").len(), 2);
    assert!(!w.exists("st/listen/listen.json"));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_all_serves_each_project_with_a_target() {
    let w = Bench::new();
    w.project("empty", json!({}));
    let run = w.expose(&["--all-projects", "--all"]).await;
    let out = run.out();
    let lines: Vec<&str> = out.split('\n').collect();
    assert_eq!(
        lines[1..5],
        [
            "[listen] default: all 3 targets",
            "[listen] staging: all 1 target",
            "[listen] default is not running: its calls are refused until you start it",
            "[listen] staging is not running: its calls are refused until you start it",
        ]
    );
    let token = run.token();
    assert_eq!(rpc(w.port, &token, "/p/empty/mcp", ping()).await.0, 404);
    let answered = call(
        w.port,
        &token,
        "/mcp",
        "local_exec",
        json!({"target": "infra", "command": "cat a.txt"}),
    )
    .await;
    assert!(
        answered.contains("no active session") || answered.contains("ksproxy start"),
        "{answered}"
    );
    run.signals.send(Signal::Terminate);
    assert_eq!(run.end().await.code, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_is_there_shows_its_dates_and_without_a_terminal_none_is_made() {
    let w = Bench::new();
    let listen = w.listen();
    let r = w.refused_on(&["--all", "--listen", &listen], false).await;
    assert_eq!(
        (r.code, r.err.as_str()),
        (
            1,
            "a new token is shown only on a terminal: run this expose once with its output on a terminal\n"
        )
    );
    let first = w.expose(&["staging"]).await;
    let token = first.token();
    assert_eq!(first.stop().await, 0);

    let again = w.expose_on(&["staging"], Set::default()).await;
    let out = again.out();
    let lines: Vec<&str> = out.split('\n').collect();
    let told = lines
        .iter()
        .position(|line| line.starts_with("[listen] token from 2"))
        .expect(&out);
    assert!(lines[told].contains(", expires 2"), "{out}");
    assert_eq!(
        lines[told + 1],
        format!("[listen] staging: http://{listen}/p/staging/mcp")
    );
    again.signals.send(Signal::HangUp);
    assert_eq!(again.end().await.code, 0);

    let (reader, mut writer) = std::io::pipe().unwrap();
    let set = Set {
        tty: true,
        input: Some(Input::from_fd(reader.as_raw_fd())),
        ..Set::default()
    };
    let typed = w.expose_on(&["staging", "--new-token"], set).await;
    assert_ne!(typed.token(), token);
    writer.write_all(b"\n  new-token \r\nwhat\n").unwrap();
    until("the second token", || {
        typed.out().matches("a new token was made").count() == 2
    })
    .await;
    until("the hint", || {
        typed.out().contains("[listen] type new-token to replace the token\n")
    })
    .await;
    // A last line without its end is read at the end of the input, as readline reads it.
    writer.write_all(b"new-token").unwrap();
    drop(writer);
    until("the third token", || {
        typed.out().matches("a new token was made").count() == 3
    })
    .await;
    assert_eq!(typed.stop().await, 0);
    drop(reader);

    // The token is revoked between the check before it listens and the token lines: none is made without a terminal.
    let calls = Arc::new(AtomicUsize::new(0));
    let env = w.env.clone();
    let now: ksp_wire::listener_lines::Now = Arc::new(move || {
        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
            revoke_token(&env, now_ms()).unwrap();
        }
        now_ms()
    });
    let set = Set {
        now: Some(now),
        ..Set::default()
    };
    let run = w.start_on(&["staging", "--listen", &listen], set);
    let r = run.end().await;
    assert_eq!(
        (r.code, r.err.as_str()),
        (1, "[listen] a new token is shown only on a terminal\n")
    );
    assert!(!w.exists("st/listen/listen.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_is_taken_a_second_expose_and_a_log_that_cannot_be_written() {
    let mut w = Bench::new();
    let taken = TcpListener::bind(("127.0.0.1", w.port)).unwrap();
    let listen = w.listen();
    let r = w.refused(&["staging", "--listen", &listen]).await;
    assert_eq!(r.code, 1);
    assert!(
        r.err.starts_with("[listen] cannot listen: ") && r.err.contains("EADDRINUSE"),
        "{}",
        r.err
    );
    drop(taken);

    w.port = free_port();
    w.dir("st/p/staging/logs/audit.log");
    let listen = w.listen();
    let run = w.start_on(
        &["staging", "--listen", &listen],
        Set {
            tty: true,
            ..Set::default()
        },
    );
    until("the listener lines", || {
        run.out().contains("claude mcp add") && !run.err().is_empty()
    })
    .await;
    assert!(
        run.err().starts_with("ksproxy: could not write audit log: "),
        "{}",
        run.err()
    );
    let other = format!("127.0.0.1:{}", free_port());
    let second = w.refused(&["staging", "--listen", &other]).await;
    assert_eq!(
        second.err,
        format!("another ksproxy expose is listening (pid {})\n", std::process::id())
    );
    assert_eq!(run.stop().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_output_ends_it_with_1() {
    let w = Bench::new();
    let run = w.expose(&["default/ssh"]).await;
    let token = run.token();
    run.out.closed.store(true, Ordering::SeqCst);
    // The next line of the listener is that of the first caller.
    rpc(w.port, &token, "/mcp", ping()).await;
    assert_eq!(run.end().await.code, 1);
    assert!(!w.exists("st/listen/listen.json"));
    assert!(TcpStream::connect(("127.0.0.1", w.port)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn tools_list_of_all_projects_all_stays_that_of_mcp_whatever_the_file_says_by_now() {
    let w = Bench::new();
    let run = w.expose(&["--all-projects", "--all"]).await;
    let token = run.token();
    let tools = async || {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let (_, body) = rpc(w.port, &token, "/mcp", message).await;
        let tools = js::parse(&body).unwrap()["result"]["tools"].clone();
        let names = tools.as_array().unwrap().iter().map(|tool| js::to_text(&tool["name"]));
        names.collect::<Vec<_>>()
    };
    let all = tools().await;
    assert!(
        all.contains(&"ssh_exec".to_owned()) && all.contains(&"local_exec".to_owned()),
        "{all:?}"
    );
    w.put("cfg/inventory.json", "no json");
    let unreadable = tools().await;
    assert!(
        unreadable.len() > all.len(),
        "every tool is listed, as for a local agent: {unreadable:?}"
    );
    assert_eq!(run.stop().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_check_before_it_listens_is_the_one_line_and_the_token_stays_as_it_is() {
    let w = Bench::new();
    new_token(&w.env, now_ms()).unwrap();
    let token_file = token_path(&w.env).unwrap();
    let before = std::fs::read_to_string(&token_file).unwrap();
    w.put("cert.pem", "not checked here");
    let cert = w.at("cert.pem");
    let listen = w.listen();
    let check = async |args: &[&str], tty: bool| {
        let mut words = vec!["--all", "--listen", listen.as_str()];
        words.extend(args);
        let r = w.refused_on(&words, tty).await;
        assert_eq!((r.code, r.out.as_str()), (1, ""), "{args:?}");
        r.err
    };
    assert_eq!(
        check(&["--listen", "192.0.2.10:7443"], true).await,
        "--listen: 192.0.2.10 is not a loopback or private address of this machine\n"
    );
    let (cert_x, cert_y) = (format!("{cert}x"), format!("{cert}y"));
    assert_eq!(
        check(&["--tls-cert", &cert_x, "--tls-key", &cert], true).await,
        format!("--tls-cert: cannot read {cert_x}\n")
    );
    assert_eq!(
        check(&["--tls-cert", &cert, "--tls-key", &cert_y], true).await,
        format!("--tls-key: cannot read {cert_y}\n")
    );
    let both = check(&["--tls-cert", &cert, "--tls-key", &cert], true).await;
    assert!(
        both.starts_with("--tls-cert and --tls-key cannot be used together: ") && both.ends_with('\n'),
        "{both}"
    );
    // Another live listener: refused also with --new-token, so its token stays as it is.
    let parent = std::os::unix::process::parent_id();
    w.put(
        "st/listen/listen.json",
        js::stringify(&json!({"version": 1, "pid": parent})),
    );
    for extra in [&[][..], &["--new-token"]] {
        assert_eq!(
            check(extra, true).await,
            format!("another ksproxy expose is listening (pid {parent})\n")
        );
    }
    std::fs::remove_file(w.at("st/listen/listen.json")).unwrap();
    assert_eq!(std::fs::read_to_string(&token_file).unwrap(), before);
    std::fs::write(&token_file, "not a token file").unwrap();
    assert_eq!(
        check(&[], true).await,
        format!("cannot read {token_file}: run expose with --new-token to replace it\n")
    );
    assert_eq!(
        check(&["--new-token"], false).await,
        "a new token is shown only on a terminal: run this expose once with its output on a terminal\n"
    );
    // An unreadable token is replaced with --new-token.
    let run = w.expose(&["staging", "--new-token"]).await;
    assert!(run.token().starts_with("ksp_"));
    assert_eq!(run.stop().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_cannot_be_made_once_it_listens_closes_the_listener_again() {
    let w = Bench::new();
    // A folder where token.json goes: listen.json can still be claimed, so the listener starts.
    w.dir("st/listen/token.json");
    let listen = w.listen();
    let r = w.refused(&["staging", "--listen", &listen, "--new-token"]).await;
    assert_eq!(r.code, 1);
    assert!(r.out.starts_with("[listen] listening on "), "{}", r.out);
    assert!(r.err.starts_with("[listen] cannot listen: "), "{}", r.err);
    assert!(!w.exists("st/listen/listen.json"));
    assert!(TcpStream::connect(("127.0.0.1", w.port)).is_err());
    assert!(
        w.exposure("p/staging/").is_empty(),
        "no row says that anything was exposed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_expires_soon_is_said_at_the_start_and_on_each_tick() {
    let w = Bench::new();
    new_token(&w.env, now_ms() - 350 * 24 * 60 * 60 * 1000).unwrap();
    let set = Set {
        tty: true,
        warn_every: Some(Duration::from_millis(20)),
        ..Set::default()
    };
    let run = w.expose_on(&["staging"], set).await;
    let warning = |line: &str| {
        line.starts_with("[listen] the token expires on ") && line.ends_with("; type new-token to replace it")
    };
    until("three warnings", || {
        run.out().lines().filter(|line| warning(line)).count() >= 3
    })
    .await;
    assert_eq!(run.stop().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_flags_of_start_that_are_not_enough_or_that_do_not_go_together() {
    let w = Bench::new();
    for args in [
        &["--project", "staging"][..],
        &["--project=default,staging"],
        &["--all-projects"],
    ] {
        assert_eq!(refusal(&w, args).await, (1, NEEDS_WHAT.to_owned(), false), "{args:?}");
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
        assert_eq!(refusal(&w, args).await, (2, line, true), "{args:?}");
    }
    let one = |flag: &str| format!("--{flag} names targets of one project; use it with a single --project");
    let usage: &[(&[&str], String)] = &[
        (&["--project", "default,staging", "--ssh", "web1"], one("ssh")),
        (&["--all-projects", "--ssh", "web1", "--all"], one("ssh")),
        (&["--local", "infra", "--all-projects"], one("local")),
        (&["--project", "staging", "--all-projects"], "--all-projects and --project cannot be given together".into()),
        (&["--all-projects", "--all-projects"], "--all-projects given twice".into()),
        (&["--project", "staging", "--project=staging"], "--project given twice".into()),
        (&["--project", "staging,staging", "--all"], "--project names staging twice".into()),
        (
            &["--project", "Shop", "--all"],
            "--project: a project name is 1 to 24 characters: lower-case letters, digits, \"-\" and \"_\", starting with a letter or a digit".into(),
        ),
        (&["--all", "--project="], "--project needs a project name".into()),
    ];
    for (args, line) in usage {
        assert_eq!(refusal(&w, args).await, (2, line.clone(), true), "{args:?}");
    }
    let r = w.refused(&["--listen", "127.0.0.1:1", "--ssh"]).await;
    assert_eq!(r.code, 2);
    assert!(
        r.err.starts_with("--ssh needs a comma-separated list of names\n"),
        "{}",
        r.err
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
        assert_eq!(refusal(&w, &["--all", flag]).await, (2, line, true), "{flag}");
    }
    assert!(!w.exists("st/listen/listen.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_or_a_project_that_does_not_exist_is_said_as_start_says_it() {
    let w = Bench::new();
    let said = async |args: &[&str]| {
        let mut words = args.to_vec();
        words.extend(LISTEN);
        let r = w.refused(&words).await;
        assert_eq!(r.out, "", "{args:?}");
        (r.code, r.err)
    };
    let unknown = |kind: &str, name: &str, known: &str| {
        (
            1,
            format!("unknown {kind} target \"{name}\"; known {kind} targets: {known}\n"),
        )
    };
    assert_eq!(said(&["--ssh", "nope"]).await, unknown("ssh", "nope", "web1, db1"));
    assert_eq!(
        said(&["--local", "infra", "--ssh", "web1,nope"]).await,
        unknown("ssh", "nope", "web1, db1")
    );
    assert_eq!(
        said(&["--project", "staging", "--local", "infra"]).await,
        unknown("local", "infra", "none")
    );
    assert_eq!(said(&["--ssh="]).await, (1, "nothing selected\n".to_owned()));
    let missing = w.at("cfg/projects/nope.json");
    let gone = (
        1,
        format!("inventory not found: {missing}; run: ksproxy init --project nope\n"),
    );
    assert_eq!(said(&["--project", "nope", "--all"]).await, gone);
    assert_eq!(said(&["--project", "nope", "--ssh", "web1"]).await, gone);
    assert_eq!(said(&["--project", "staging,nope", "--all"]).await, gone);
    w.project("empty", json!({}));
    assert_eq!(
        said(&["--project", "empty", "--all"]).await,
        (1, "empty: the project empty has no target\n".to_owned())
    );
    assert!(!w.exists("st/listen/listen.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_flags_of_start_serve_what_they_name_and_nothing_of_the_rest() {
    let mut w = Bench::new();
    w.project("other", json!({"ssh": [ssh_target("web1")]}));
    let paths = ["/mcp", "/p/staging/mcp", "/p/other/mcp"];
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
        let mut words = args.to_vec();
        words.push("--new-token");
        let run = w.expose(&words).await;
        let lines: Vec<String> = run
            .out()
            .lines()
            .filter(|line| {
                line.contains(" target:")
                    || line.contains(" targets:")
                    || line.ends_with(" target")
                    || line.ends_with(" targets")
            })
            .map(str::to_owned)
            .collect();
        let want: Vec<String> = counts.iter().map(|count| format!("[listen] {count}")).collect();
        assert_eq!(lines, want, "{args:?}");
        let token = run.token();
        for (path, status) in paths.iter().zip(statuses) {
            assert_eq!(rpc(w.port, &token, path, ping()).await.0, *status, "{args:?} {path}");
        }
        assert_eq!(run.stop().await, 0);
        w.port = free_port();
    }
    // A target that is not exposed is answered as one that does not exist.
    let run = w.expose(&["--ssh", "db1", "--new-token"]).await;
    let token = run.token();
    let asked = async |server: &str| {
        call(
            w.port,
            &token,
            "/mcp",
            "ssh_exec",
            json!({"server": server, "command": "uptime"}),
        )
        .await
    };
    let hidden = asked("web1").await;
    let unknown = asked("nope").await;
    assert_eq!(hidden, unknown.replace("nope", "web1"));
    assert!(!unknown.contains("web1"), "{unknown}");
    assert_eq!(run.stop().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_project_named_default_changes_nothing_for_a_line_that_does_not_say_default() {
    let mut w = Bench::new();
    w.project("default", json!({"ssh": [ssh_target("old1")]}));
    for (args, count) in [
        (&["--all"][..], "all 3 targets"),
        (&["--ssh", "db1"], "1 of 3 targets: ssh/db1"),
    ] {
        let mut words = args.to_vec();
        words.push("--new-token");
        let run = w.expose(&words).await;
        let line = format!("[listen] default: {count}");
        assert!(run.out().lines().any(|one| one == line), "{}", run.out());
        assert_eq!(run.stop().await, 0);
        w.port = free_port();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_without_a_target_are_left_out_and_said_only_when_none_is_left() {
    let w = Bench::new();
    w.project(
        "ports",
        json!({"portforwards": {"ssh": [{"name": "db", "host": "bastion1.example.com", "to": "192.0.2.20:5432", "localPort": 15432}], "kubernetes": []}}),
    );
    w.project("empty", json!({}));
    assert_eq!(
        refusal(&w, &["--project", "ports,empty", "--all"]).await,
        (1, "ports: the project ports has no target".to_owned(), false)
    );
    let run = w
        .expose(&["--project", "default,ports,empty,staging", "--all", "--new-token"])
        .await;
    let lines: Vec<String> = run
        .out()
        .lines()
        .filter(|line| {
            line.contains(" target") && !line.contains("claude") || line.contains("ports") || line.contains("empty")
        })
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines,
        ["[listen] default: all 3 targets", "[listen] staging: all 1 target"]
    );
    assert_eq!(run.err(), "");
    assert!(w.exposure("p/ports/").is_empty());
    let token = run.token();
    assert_eq!(rpc(w.port, &token, "/p/ports/mcp", ping()).await.0, 404);
    assert_eq!(run.stop().await, 0);
}
