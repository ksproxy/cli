//! The usage and argument cases of `ksproxy start`, and test/start-no-listen.test.js. The run itself is the part
//! start and the full screen the part screen.

use std::io::Write as _;
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::{Arc, Mutex};

use ksp_commands::run_with;
use ksp_start::input::Input;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};

use crate::common::{Keep, Ran, Screen, World, host, run, run_on};
use crate::doctor::until;
use crate::vault::lock;

const AT: &str = "192.0.2.10:7443";
const TLS: &str = " --tls-cert FILE --tls-key FILE";

// What was given, the option that the line starts with, and what it says after HOST:PORT: every old option of the line.
fn ways() -> Vec<(Vec<&'static str>, &'static str, String)> {
    let token = " --new-token".to_owned();
    vec![
        (vec!["--listen", AT], "--listen", String::new()),
        (vec!["--listen=192.0.2.10:7443"], "--listen", String::new()),
        (vec!["--listen"], "--listen", String::new()),
        (vec!["--new-token"], "--new-token", token.clone()),
        (
            vec!["--tls-cert", "cert.pem", "--tls-key", "key.pem"],
            "--tls-cert",
            TLS.to_owned(),
        ),
        (vec!["--tls-key=key.pem"], "--tls-key", TLS.to_owned()),
        (vec!["--tls-cert", "cert.pem"], "--tls-cert", TLS.to_owned()),
        (
            vec!["--listen", AT, "--tls-cert", "cert.pem", "--tls-key", "key.pem"],
            "--listen",
            TLS.to_owned(),
        ),
        (
            vec![
                "--new-token",
                "--listen",
                AT,
                "--tls-key=key.pem",
                "--tls-cert=cert.pem",
            ],
            "--new-token",
            format!("{TLS} --new-token"),
        ),
        (
            vec!["--listen", AT, "--listen", "127.0.0.1:7443", "--new-token"],
            "--listen",
            token,
        ),
    ]
}

fn line(command: &str, flag: &str, which: &str, rest: &str) -> String {
    let beside = if command == "start" { "it" } else { "ksproxy start" };
    format!(
        "{command} has no {flag} any more: run \"ksproxy expose {which} --listen HOST:PORT{rest}\" beside {beside}\n"
    )
}

fn world() -> World {
    let w = World::new();
    w.inventory(serde_json::json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]}));
    w
}

async fn answer(w: &World, args: &[&str]) -> (i32, String, String) {
    let Ran { code, out, err } = run(args, &w.env).await;
    (code, out, err)
}

#[tokio::test]
async fn options_of_the_listener_end_with_1_and_one_line_that_serves_the_same_with_every_one_of_them() {
    let w = world();
    for command in ["start", "doctor"] {
        for (given, flag, rest) in ways() {
            let mut args = vec![command, "--all"];
            args.extend(&given);
            let want = (1, String::new(), line(command, flag, "--all", &rest));
            assert_eq!(answer(&w, &args).await, want, "{given:?}");
        }
    }
}

#[tokio::test]
async fn the_line_names_the_projects_of_the_line_and_all_with_all_projects_only() {
    let w = world();
    let projects: &[(&[&str], &str)] = &[
        (&[], "--all"),
        (&["--project", "default"], "--all"),
        (&["--project", "shop"], "--project shop --all"),
        (&["--project=shop,ops"], "--project shop,ops --all"),
        (&["--project", "default,shop"], "--project default,shop --all"),
        (&["--all-projects"], "--all-projects --all"),
    ];
    for command in ["start", "doctor"] {
        for (given, which) in projects {
            let mut before = vec![command];
            before.extend(*given);
            before.extend(["--all", "--listen", AT]);
            let mut after = vec![command, "--listen", AT];
            after.extend(*given);
            after.push("--all");
            for args in [before, after] {
                let want = (1, String::new(), line(command, "--listen", which, ""));
                assert_eq!(answer(&w, &args).await, want, "{args:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_wrong_project_is_the_usage_error_as_before_and_portforward_knows_no_option_of_the_listener() {
    let w = world();
    for args in [
        &["start", "--listen", AT, "--project"][..],
        &["doctor", "--project", "Shop", "--listen", AT],
    ] {
        let (code, _, err) = answer(&w, args).await;
        assert_eq!(code, 2, "{args:?}");
        assert!(err.starts_with("--project"), "{err}");
    }
    for flag in ["--listen", "--new-token", "--tls-cert", "--tls-key"] {
        let (code, _, err) = answer(&w, &["portforward", flag]).await;
        assert_eq!(code, 2, "{flag}");
        assert_eq!(
            err.split('\n').next(),
            Some(format!("unknown option for portforward: {flag}").as_str())
        );
    }
}

#[tokio::test]
async fn the_usage_names_the_listener_for_expose_only() {
    let w = world();
    let (_, out, _) = answer(&w, &["--help"]).await;
    let lines: Vec<&str> = out
        .split('\n')
        .filter(|line| {
            ["--listen", "--new-token", "--tls-"]
                .iter()
                .any(|one| line.contains(one))
        })
        .collect();
    assert_eq!(
        lines,
        [
            "  expose (--all | --ssh a,b ... | ENTRY[,ENTRY...]) --listen HOST:PORT",
            "        [--project a,b | --all-projects] [--new-token]",
            "        [--tls-cert FILE --tls-key FILE]",
        ]
    );
}

// A start on a terminal whose standard input, standard error or both are terminals.
async fn on(w: &World, args: &[&str], stdin: bool, stderr: bool) -> (i32, String) {
    let err = Arc::new(Keep {
        tty: stderr,
        ..Keep::default()
    });
    let mut made = host(Arc::default(), err.clone());
    made.input_tty = Some(stdin);
    let words = args.iter().map(|word| (*word).to_owned()).collect();
    let code = run_with(words, w.env.clone(), made).await;
    let err = err.text.lock().unwrap().clone();
    (code, err)
}

#[tokio::test]
async fn interactive_needs_a_terminal_on_input_and_error_and_takes_no_log_format() {
    let mut w = world();
    for flag in ["--interactive", "-i"] {
        let (code, err) = on(&w, &["start", "--all", flag, "--log-format", "json"], true, true).await;
        assert_eq!(code, 2);
        assert!(
            err.starts_with("--interactive cannot be used with --log-format\nUsage: ksproxy"),
            "{err}"
        );
        for (stdin, stderr) in [(false, false), (true, false), (false, true)] {
            let (code, err) = on(&w, &["start", "--all", flag], stdin, stderr).await;
            assert_eq!(code, 2);
            assert!(
                err.starts_with("--interactive needs a terminal\nUsage: ksproxy"),
                "{err}"
            );
        }
    }
    w.env.insert("TERM".into(), "dumb".into());
    for flag in ["--interactive", "-i"] {
        let (code, err) = on(&w, &["start", "--all", flag], true, true).await;
        assert_eq!(code, 2);
        assert!(err.starts_with("--interactive needs a terminal\n"), "{err}");
    }
    let (_, _, err) = answer(&w, &["doctor", "-i"]).await;
    assert!(err.starts_with("unknown option for doctor: -i\n"), "{err}");
}

#[tokio::test]
async fn view_needs_a_terminal_on_standard_error() {
    let w = world();
    for tty in [false, true] {
        // Standard output as a terminal is not enough.
        let r = run_on(
            &["start", "--all", "--view"],
            &w.env,
            Screen {
                tty: false,
                stdin: tty,
                ..Screen::default()
            },
        )
        .await;
        assert_eq!(
            (r.code, r.out.as_str(), r.err.as_str()),
            (1, "", "--view needs a terminal\n")
        );
    }
    for (args, text) in [
        (
            &["start", "--all", "--view=yes"][..],
            "unknown option for start: --view=yes",
        ),
        (&["start", "--all", "--view="], "unknown option for start: --view="),
        (&["doctor", "--all", "--view"], "unknown option for doctor: --view"),
    ] {
        let (code, _, err) = answer(&w, args).await;
        assert_eq!(code, 2, "{args:?}");
        assert!(err.starts_with(&format!("{text}\nUsage: ksproxy <command>")), "{err}");
    }
}

#[tokio::test]
async fn log_and_check_refuse_extra_ca_file_as_any_flag_they_do_not_know() {
    let w = world();
    let (code, _, err) = answer(&w, &["log", "--extra-ca-file", "/certs/proxy-root.pem"]).await;
    assert_eq!(code, 2);
    assert!(
        err.starts_with("unknown option for log: --extra-ca-file\nUsage:"),
        "{err}"
    );
    let (code, out, err) = answer(
        &w,
        &[
            "check",
            "--extra-ca-file",
            "/certs/proxy-root.pem",
            "ssh",
            "web1",
            "uptime",
        ],
    )
    .await;
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.starts_with("usage: ksproxy check [--project NAME] <"), "{err}");
}

// A start that runs through the command line, with the stand-in ssh: its host, its end and what it wrote.
pub(crate) struct Running {
    signals: ProcessSignals,
    out: Arc<Keep>,
    err: Arc<Keep>,
    done: tokio::task::JoinHandle<i32>,
}

impl Running {
    pub(crate) async fn new(w: &World, args: &[&str]) -> Running {
        let out = Arc::new(Keep::default());
        let err = Arc::new(Keep::default());
        let signals = ProcessSignals::listen().unwrap();
        let mut made = host(out.clone(), err.clone());
        made.signals = Some(signals.clone());
        made.input_tty = Some(false);
        let words = args.iter().map(|word| (*word).to_owned()).collect();
        let env = w.env.clone();
        let done = tokio::spawn(async move { run_with(words, env, made).await });
        let run = Running {
            signals,
            out,
            err,
            done,
        };
        until("the session", || {
            assert!(!run.done.is_finished(), "{}", lock(&run.err.text));
            lock(&run.out.text).contains("Leave this running")
        })
        .await;
        run
    }

    pub(crate) async fn stop(self) -> (i32, String) {
        self.signals.send(Signal::Interrupt);
        until("the run to end", || self.done.is_finished()).await;
        let code = self.done.await.unwrap();
        let err = lock(&self.err.text).clone();
        (code, err)
    }
}

fn served() -> World {
    let mut w = world();
    let ssh = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh");
    w.env.insert("KSPROXY_SSH".into(), ssh.into());
    w.env.insert("NO_COLOR".into(), "1".into());
    w
}

#[tokio::test(flavor = "multi_thread")]
async fn one_project_runs_through_start_and_takes_a_reconnect() {
    let w = served();
    let run = Running::new(&w, &["start", "--ssh", "web1"]).await;
    assert!(w.exists("st/session/session.json"));
    let asked = w.run(&["reconnect", "web1"]).await;
    assert_eq!((asked.code, asked.out.as_str()), (0, "ssh web1 UP\n"), "{}", asked.err);
    let wrong = w.run(&["reconnect"]).await;
    assert_eq!(wrong.code, 2);
    assert!(
        wrong
            .err
            .starts_with("usage: ksproxy reconnect [--project NAME] TARGET\nUsage: ksproxy"),
        "{}",
        wrong.err
    );
    let (code, err) = run.stop().await;
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("CLOSING") && err.contains("Ctrl-C"), "{err}");
    assert!(!w.exists("st/session/session.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn several_projects_run_through_start_many() {
    let w = served();
    w.project(
        "shop",
        serde_json::json!({"ssh": [{"name": "web1", "host": "web1.shop.example", "allow": ["uptime"]}]}),
    );
    for args in [
        &["start", "--project", "default,shop", "--all"][..],
        &["start", "--all-projects", "--all"],
    ] {
        let run = Running::new(&w, args).await;
        assert!(w.exists("st/session/session.json") && w.exists("st/p/shop/session/session.json"));
        let (code, err) = run.stop().await;
        assert_eq!(code, 0, "{args:?}: {err}");
        assert!(err.contains("shop/web1"), "{err}");
    }
    // A project by its name runs as one, without the prefix.
    let run = Running::new(&w, &["start", "--project", "shop", "--all"]).await;
    let (code, err) = run.stop().await;
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("shop/web1"), "{err}");
}

// A stream that says it is a terminal of 100 by 20.
#[derive(Default)]
struct Terminal(Mutex<String>);

impl Stream for Terminal {
    fn write(&self, text: &str) -> std::io::Result<()> {
        lock(&self.0).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn columns(&self) -> Option<u64> {
        Some(100)
    }
    fn rows(&self) -> Option<u64> {
        Some(20)
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

// If the terminal gives its keys one by one, and Ctrl-C as a key.
fn raw(terminal: &std::fs::File) -> bool {
    // SAFETY: termios is a plain C struct that tcgetattr fills; all zeros is a value of it.
    #[allow(unsafe_code)]
    let mut set: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: the descriptor is open, and tcgetattr writes into the struct.
    #[allow(unsafe_code)]
    let got = unsafe { libc::tcgetattr(terminal.as_raw_fd(), &raw mut set) };
    got == 0 && set.c_lflag & (libc::ICANON | libc::ISIG) == 0
}

// The two ends of a new terminal: what is written to the first is typed on the second.
fn pty() -> (std::fs::File, std::fs::File) {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty writes the two descriptors; the three pointers that may be null are.
    #[allow(unsafe_code)]
    let made = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(made, 0);
    // SAFETY: both descriptors are open and owned by nothing else.
    #[allow(unsafe_code)]
    unsafe {
        (std::fs::File::from_raw_fd(master), std::fs::File::from_raw_fd(slave))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn interactive_opens_the_screen_and_gives_the_terminal_back() {
    const FULL: &str = "\u{1b}[?1049h";
    const LEAVE: &str = "\u{1b}[?1049l";
    let mut w = served();
    w.env.insert("TERM".into(), "xterm".into());
    let (mut master, slave) = pty();
    let err = Arc::new(Terminal::default());
    let out = Arc::new(Keep::default());
    let mut made = host(out.clone(), Arc::default());
    made.io.stderr = err.clone();
    made.input = Some(Input::from_fd(slave.as_raw_fd()));
    let words = ["start", "--all", "-i"].map(str::to_owned).to_vec();
    let env = w.env.clone();
    let done = tokio::spawn(async move { run_with(words, env, made).await });
    // The screen writes this before it sets raw mode: a Ctrl-C typed in between would be lost.
    until("the full screen in raw mode", || {
        lock(&err.0).contains(FULL) && raw(&slave)
    })
    .await;
    master.write_all(b"\x03").unwrap();
    until("the run to end", || done.is_finished()).await;
    assert_eq!(done.await.unwrap(), 0, "{}", lock(&err.0));
    let said = lock(&err.0).clone();
    assert!(said.contains(LEAVE), "{said}");
    assert!(said.rfind("CLOSING") > said.rfind(LEAVE), "{said}");
    drop(slave);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_names_of_portforward_are_handed_to_start() {
    let w = served();
    let r = w.run(&["start", "--ssh", "web1", "--portforward", "nope"]).await;
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(r.err.starts_with("unknown portforward target \"nope\""), "{}", r.err);
}

// What a caller of the listener sees is what expose was asked to serve, also of a session that holds more.
#[tokio::test(flavor = "multi_thread")]
async fn expose_answers_for_what_it_serves_only() {
    let w = served();
    w.inventory(serde_json::json!({"ssh": [
        {"name": "web1", "host": "web1.example.com", "allow": ["uptime"]},
        {"name": "db1", "host": "db1.example.com", "allow": ["uptime"]},
    ]}));
    let session = Running::new(&w, &["start", "--all"]).await;
    let port = crate::ports::free_port();
    let out = Arc::new(Terminal::default());
    let signals = ProcessSignals::listen().unwrap();
    let mut made = host(Arc::default(), Arc::default());
    made.io.stdout = out.clone();
    made.signals = Some(signals.clone());
    made.input_tty = Some(false);
    let listen = format!("127.0.0.1:{port}");
    let words = ["expose", "default/ssh/db1", "--listen", &listen]
        .map(str::to_owned)
        .to_vec();
    let exposed = tokio::spawn(run_with(words, w.env.clone(), made));
    until("the token", || lock(&out.0).contains("claude mcp add")).await;
    let said = lock(&out.0).clone();
    let token = said
        .split("Bearer ")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_targets","arguments":{}}}"#;
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {listen}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let answer = tokio::task::spawn_blocking(move || {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        std::io::Read::read_to_string(&mut stream, &mut answer).ok();
        answer
    })
    .await
    .unwrap();
    assert!(answer.contains("db1") && !answer.contains("web1"), "{answer}");
    signals.send(Signal::Interrupt);
    assert_eq!(exposed.await.unwrap(), 0);
    assert_eq!(session.stop().await.0, 0);
}
