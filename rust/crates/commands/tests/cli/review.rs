//! The points of the review of the part commands.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::traits::Boxed;
use ksp_commands::run_with;
use ksp_inventory::select::Item;
use ksp_start::input::Input;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::Picker;

use crate::common::{Keep, World, host};
use crate::doctor::until;
use crate::secrets::Fake;
use crate::vault::lock;

// A standard output that takes nothing, with this error of the system.
struct Broken(i32);

impl Stream for Broken {
    fn write(&self, _: &str) -> std::io::Result<()> {
        Err(std::io::Error::from_raw_os_error(self.0))
    }
    fn is_tty(&self) -> bool {
        false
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

async fn onto(w: &World, args: &[&str], errno: i32) -> (i32, String) {
    let err = Arc::new(Keep::default());
    let mut made = host(Arc::default(), err.clone());
    made.io.stdout = Arc::new(Broken(errno));
    let words = args.iter().map(|word| (*word).to_owned()).collect();
    let code = run_with(words, w.env.clone(), made).await;
    let err = lock(&err.text).clone();
    (code, err)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_standard_output_that_cannot_be_written_is_said_and_ends_with_1() {
    let w = World::new();
    w.inventory(serde_json::json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]}));
    w.log(
        "st/logs/audit.log",
        &[serde_json::json!({"ts": "2026-11-20T12:00:00.000Z", "event": "list"})],
    );
    let cases: &[&[&str]] = &[
        &["log"],
        &["log", "--json"],
        &["list"],
        &["status"],
        &["token"],
        &["mcp-template", "claude"],
        &["--version"],
        &["--help"],
        &["check", "ssh", "web1", "uptime"],
    ];
    for args in cases {
        let (code, err) = onto(&w, args, libc::ENOSPC).await;
        assert_eq!(
            (code, err.as_str()),
            (1, "ksproxy: ENOSPC: no space left on device, write\n"),
            "{args:?}"
        );
    }
    let (code, err) = onto(&w, &["init", "--project", "new"], libc::ENOSPC).await;
    assert_eq!(
        (code, err.as_str()),
        (1, "ksproxy: ENOSPC: no space left on device, write\n")
    );
    // A pipe that is closed, as of `| head`, is no error to say: the code of the command stays.
    for (args, own) in [
        (&["log"][..], 0),
        (&["--version"], 0),
        (&["check", "ssh", "web1", "rm"], 1),
    ] {
        let (code, err) = onto(&w, args, libc::EPIPE).await;
        assert_eq!((code, err.as_str()), (own, ""), "{args:?}");
    }
}

// A SIGINT from outside at a question, which Node leaves to end the process.
#[tokio::test(flavor = "multi_thread")]
async fn sigint_at_the_hidden_question_of_secrets_set_ends_it() {
    let w = World::new();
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
    let err = Arc::new(Keep::default());
    let signals = ProcessSignals::listen().unwrap();
    let mut made = host(Arc::default(), err.clone());
    made.signals = Some(signals.clone());
    made.terminal = Some(Input::from_fd(slave).terminal(&made.io, signals.interrupt()));
    made.vault = Some(Arc::new(Fake::default()));
    let words = ["secrets", "set", "TOKEN"].map(str::to_owned).to_vec();
    let env = w.env.clone();
    let done = tokio::spawn(async move { run_with(words, env, made).await });
    until("the question", || lock(&err.text).contains("TOKEN")).await;
    signals.send(Signal::Interrupt);
    until("the end", || done.is_finished()).await;
    assert_eq!(done.await.unwrap(), 130);
    // SAFETY: both descriptors are open, and nothing reads them any more.
    #[allow(unsafe_code)]
    unsafe {
        libc::close(master);
        libc::close(slave);
    }
}

struct Never;

impl Picker for Never {
    fn pick<'a>(&'a self, _: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sigint_in_the_picker_of_portforward_ends_it() {
    let w = World::new();
    w.inventory(serde_json::json!({"portforwards": {"ssh": [{"name": "db", "host": "bastion1.example.com", "to": "db1.example.com:5432", "localPort": 15432}]}}));
    let signals = ProcessSignals::listen().unwrap();
    let mut made = host(Arc::default(), Arc::default());
    made.signals = Some(signals.clone());
    made.input_tty = Some(true);
    made.picker = Some(Arc::new(Never));
    let words = vec!["portforward".to_owned()];
    let env = w.env.clone();
    let done = tokio::spawn(async move { run_with(words, env, made).await });
    // The command listens before it asks.
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        signals.send(Signal::Interrupt);
    }
    until("the end", || done.is_finished()).await;
    assert_eq!(done.await.unwrap(), 130);
    assert!(!w.exists("st"));
}

// A standard output or error that panics at a text: a fault of the program in the middle of a command.
struct Faulty {
    on: &'static str,
    text: Mutex<String>,
}

impl Faulty {
    fn on(on: &'static str) -> Arc<Faulty> {
        Arc::new(Faulty {
            on,
            text: Mutex::default(),
        })
    }
}

impl Stream for Faulty {
    fn write(&self, text: &str) -> std::io::Result<()> {
        assert!(!text.contains(self.on), "a fault of the test");
        lock(&self.text).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn columns(&self) -> Option<u64> {
        Some(200)
    }
    fn rows(&self) -> Option<u64> {
        Some(50)
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

fn served() -> World {
    let mut w = World::new();
    w.env.insert(
        "KSPROXY_SSH".into(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh").into(),
    );
    w.env.insert("NO_COLOR".into(), "1".into());
    w.inventory(serde_json::json!({
        "targets": {"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]},
        "portforwards": {"ssh": [{"name": "db", "host": "bastion1.example.com", "to": "db1.example.com:5432", "localPort": free_port()}]},
    }));
    w
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_panic_in_portforward_the_ports_are_closed_and_logged_and_the_code_is_1() {
    let w = served();
    let out = Faulty::on("Leave this running");
    let err = Arc::new(Keep::default());
    let mut made = host(Arc::default(), err.clone());
    made.io.stdout = out;
    made.input_tty = Some(true);
    let words = ["portforward", "--all"].map(str::to_owned).to_vec();
    assert_eq!(run_with(words, w.env.clone(), made).await, 1);
    let err = lock(&err.text).clone();
    assert!(
        err.contains("CLOSING") && err.contains("error: internal error\n"),
        "{err}"
    );
    assert!(err.ends_with("1 port closed\n"), "{err}");
    let log = w.read("st/logs/audit.log");
    assert!(
        log.contains("portforward_open") && log.contains("portforward_close"),
        "{log}"
    );
    let left = std::fs::read_dir(w.at("st")).unwrap().flatten();
    assert!(
        left.map(|one| one.file_name())
            .all(|name| !name.to_string_lossy().starts_with("f-"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_panic_in_expose_it_is_unexposed_in_the_log_and_the_code_is_1() {
    let w = served();
    let listen = format!("127.0.0.1:{}", free_port());
    let err = Arc::new(Keep::default());
    let mut made = host(Arc::default(), err.clone());
    made.io.stdout = Faulty::on("the token expires on");
    made.input_tty = Some(false);
    // A token that expires soon: its warning comes once the listener runs and is in the log.
    ksp_wire::token::new_token(&w.env, ksp_base::time::now_ms() - 350 * 24 * 60 * 60 * 1000).unwrap();
    let words = ["expose", "default/ssh", "--listen", &listen]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(run_with(words, w.env.clone(), made).await, 1);
    let err = lock(&err.text).clone();
    assert!(err.contains("[listen] error: internal error\n"), "{err}");
    let log = w.read("st/logs/audit.log");
    assert!(
        log.contains("session_exposed") && log.contains("session_unexposed"),
        "{log}"
    );
    assert!(!w.exists("st/listen/listen.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_panic_in_doctor_the_target_is_closed_and_the_line_says_why() {
    let w = served();
    let out = Faulty::on("connected");
    let mut made = host(Arc::default(), Arc::default());
    made.io.stdout = out.clone();
    let words = ["doctor", "--ssh", "web1"].map(str::to_owned).to_vec();
    let mut env = w.env.clone();
    env.insert("KSPROXY_FAKE_LOG".into(), w.at("ssh.log"));
    assert_eq!(run_with(words, env, made).await, 1);
    let out = lock(&out.text).clone();
    assert!(out.contains("stopped: error: internal error\n"), "{out}");
    assert!(out.ends_with("of 1 targets OK\n"), "{out}");
    assert!(w.read("ssh.log").contains("|-O|exit|"));
    let left = std::fs::read_dir(w.at("st")).unwrap().flatten();
    assert!(
        left.map(|one| one.file_name())
            .all(|name| !name.to_string_lossy().starts_with("d-"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_in_validate_ends_with_1() {
    let w = served();
    let mut made = host(Arc::default(), Arc::default());
    made.io.stdout = Faulty::on("web1");
    let words = vec!["validate".to_owned()];
    assert_eq!(run_with(words, w.env.clone(), made).await, 1);
}
