//! test/start-inproc.test.js and test/start-inproc2.test.js: what their whole sessions check that the other files here
//! do not.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/two.rs"]
mod two;

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ksp_base::js;
use ksp_base::traits::Boxed;
use ksp_inventory::select::Item;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::Picker;
use ksp_wire::log_format::parse_log_format;
use serde_json::{Value, json};
use session::{World, run};
use two::{all, call, listening, only, row, rows, sockets, two, until};

#[test]
fn fake_kubectl() {
    kubectl::proxy();
}

type Then = (&'static str, Box<dyn FnOnce() + Send>);

/// A stream that keeps what is written and does `then` at the first write that holds `wanted`.
#[derive(Default)]
struct Watched {
    text: Mutex<String>,
    then: Mutex<Option<Then>>,
    broken: AtomicBool,
    columns: AtomicU64,
}

impl Watched {
    fn text(&self) -> String {
        self.text.lock().expect("a lock").clone()
    }

    fn at(&self, wanted: &'static str, then: impl FnOnce() + Send + 'static) {
        *self.then.lock().expect("a lock") = Some((wanted, Box::new(then)));
    }
}

impl Stream for Watched {
    fn write(&self, text: &str) -> io::Result<()> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.text.lock().expect("a lock").push_str(text);
        let mut then = self.then.lock().expect("a lock");
        if then.as_ref().is_some_and(|(wanted, _)| text.contains(wanted))
            && let Some((_, then)) = then.take()
        {
            then();
        }
        Ok(())
    }
    fn is_tty(&self) -> bool {
        self.columns.load(Ordering::SeqCst) > 0
    }
    fn columns(&self) -> Option<u64> {
        Some(self.columns.load(Ordering::SeqCst)).filter(|columns| *columns > 0)
    }
    fn rows(&self) -> Option<u64> {
        self.columns().map(|_| 40)
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_names_name_the_known_ones_and_an_empty_kind_says_none() {
    let two = two();
    for (kind, said) in [
        ("kubernetes", "unknown kube target \"nope\"; known kube targets: lab\n"),
        ("ssh", "unknown ssh target \"nope\"; known ssh targets: web1\n"),
    ] {
        let (code, _, err) = run(&two.world.env, only(kind, "nope"), |_| {}).ended().await;
        assert_eq!((code, err.as_str()), (Ok(1), said));
    }
    let none = World::new(&json!({ "targets": {} }));
    let (code, _, err) = run(&none.env, only("kubernetes", "x"), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, "unknown kube target \"x\"; known kube targets: none\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stderr_that_fails_stops_the_session_without_a_line_on_stdout() {
    let two = two();
    let err = Arc::new(Watched::default());
    let stream = err.clone();
    let mut world = two.world;
    world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    let running = run(&world.env, only("ssh", "web1"), |host| host.io.stderr = stream);
    running.ready().await;
    err.broken.store(true, Ordering::SeqCst);
    // The next line for stderr is that of a lost connection.
    std::fs::remove_file(world.state("s/ssh-web1")).expect("lost");
    let (code, out, _) = running.ended().await;
    assert_eq!(code, Ok(0));
    assert!(!out.contains("CLOSING"), "{out}");
    assert!(world.session().is_none());
}

// The title of a question and the label and hint of each choice.
type Question = (String, Vec<(String, Option<String>)>);

/// Keeps what it is asked and answers the second.
#[derive(Default)]
struct Asked(Mutex<Vec<Question>>);

impl Picker for Asked {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let items = items
            .iter()
            .map(|item| (item.label.clone(), item.hint.clone()))
            .collect();
        self.0.lock().expect("a lock").push((title.to_owned(), items));
        Box::pin(async { Ok(Some(vec![1])) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_choices_of_ssh_show_the_description_as_the_table_does_and_never_the_host() {
    let long = format!("red \u{1b}[31m{}", "x".repeat(50));
    let world = World::new(&json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime"] },
        { "name": "web2", "host": "web2.example.com", "allow": ["uptime"] },
        { "name": "web3", "host": "web3.example.com", "description": long, "allow": ["uptime"] },
    ] } }));
    let asked = Arc::new(Asked::default());
    let picker = asked.clone();
    let running = run(&world.env, Default::default(), |host| host.hooks.picker = Some(picker));
    running.ready().await;
    let got = asked.0.lock().expect("a lock").clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, "Which ssh targets?");
    let hint = |at: usize| got[0].1[at].1.clone().unwrap_or_default();
    assert_eq!([hint(0), hint(1)], ["web box".to_owned(), String::new()]);
    assert_eq!(hint(2), format!("red \\u001b[31m{}…", "x".repeat(25)));
    assert!(!format!("{got:?}").contains("example.com"));
    let lines = rows(&running.err.text());
    assert!(lines.iter().any(|line| line.starts_with("ssh UP web2")), "{lines:?}");
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_that_cannot_be_opened_is_skipped_while_the_server_stays_up() {
    let two = two();
    std::fs::remove_file(two.world.folder.at("kube.yaml")).expect("removed");
    let running = run(&two.world.env, all(), |_| {});
    running.ready().await;
    let lines = rows(&running.err.text());
    let has = |start: &str| lines.iter().any(|line| line.starts_with(start));
    assert!(has("kube SKIPPED lab lab cluster kubeconfig not found"), "{lines:?}");
    assert!(has("ssh UP web1 web box 1 rule"), "{lines:?}");
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_right_after_a_target_came_up_leaves_the_ones_still_to_open() {
    let two = two();
    let err = Arc::new(Watched::default());
    let stream = err.clone();
    let signals: Arc<OnceLock<ProcessSignals>> = Arc::default();
    let send = signals.clone();
    err.at("UP       web1", move || {
        send.get().expect("the signals").send(Signal::Interrupt);
        // Taken before the run goes on.
        std::thread::sleep(Duration::from_millis(200));
    });
    let running = run(&two.world.env, all(), |host| {
        let _ = signals.set(host.signals.clone());
        host.io.stderr = stream;
    });
    let (code, _, _) = running.ended().await;
    assert_eq!(code, Ok(0));
    let text = err.text();
    assert!(!text.contains("lab"), "{text}");
    let lines = rows(&text);
    assert!(lines.contains(&"-- session CLOSING Ctrl-C".to_owned()), "{text}");
    assert!(
        lines.iter().any(|line| line.starts_with("-- session CLOSED 0 calls")),
        "{text}"
    );
    assert!(two.world.session().is_none());
    assert_eq!(sockets(&two.world), Vec::<String>::new());
}

// onFatal before any target is chosen: the two lines of the end go through the printer, in the form that was asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_crash_while_the_picker_is_open_prints_closing_and_closed_and_exits_1() {
    struct Crashes;
    impl Picker for Crashes {
        fn pick<'a>(&'a self, _: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
            Box::pin(async { panic!("boom") })
        }
    }
    for (format, closing, closed) in [
        (
            None,
            "TIME  --    session     CLOSING           error: internal error",
            "TIME  --    session     CLOSED            0 calls: 0 ok, 0 failed, 0 denied",
        ),
        (
            Some("{target} {status} {command}"),
            "session CLOSING  error: internal error",
            "session CLOSED   0 calls: 0 ok, 0 failed, 0 denied",
        ),
        (
            Some("json"),
            "{\"project\":\"default\",\"ts\":\"TS\",\"event\":\"session_closing\",\"message\":\"error: internal error\"}",
            "{\"project\":\"default\",\"ts\":\"TS\",\"event\":\"session_end\",\"ok\":0,\"failed\":0,\"denied\":0,\"message\":\"0 calls: 0 ok, 0 failed, 0 denied\"}",
        ),
    ] {
        let world = two().world;
        let options = ksp_start::start::StartOptions {
            log_format: format.map(|text| parse_log_format(text).expect("a format")),
            ..Default::default()
        };
        let (code, out, err) = run(&world.env, options, |host| host.hooks.picker = Some(Arc::new(Crashes)))
            .ended()
            .await;
        assert_eq!(code, Ok(1));
        assert_eq!(out, "");
        let lines: Vec<String> = err.lines().filter(|line| !line.is_empty()).map(timeless).collect();
        assert_eq!(lines, [closing, closed]);
        assert!(world.session().is_none());
        assert!(!std::path::Path::new(&world.state("logs/audit.log")).exists());
    }
}

// The time of a line, or of a JSON entry, as a fixed word.
fn timeless(line: &str) -> String {
    if let Ok(mut entry) = js::parse(line)
        && entry.get("ts").is_some()
    {
        entry["ts"] = Value::from("TS");
        return js::stringify(&entry);
    }
    let bytes = line.as_bytes();
    if bytes.len() > 8 && bytes[2] == b':' && bytes[5] == b':' {
        return format!("TIME{}", &line[8..]);
    }
    line.to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_folder_that_cannot_be_written_is_reported_and_everything_is_closed() {
    let two = two();
    let blocked = two.world.state("session/mcp.json/x");
    let err = Arc::new(Watched::default());
    let stream = err.clone();
    // A folder where a file goes: also root cannot write it.
    err.at("UP       web1", move || {
        std::fs::create_dir_all(&blocked).expect("the folder");
    });
    let (code, _, _) = run(&two.world.env, all(), |host| host.io.stderr = stream).ended().await;
    assert_eq!(code, Ok(1));
    let text = err.text();
    assert!(text.contains("CLOSING           error: E"), "{text}");
    assert!(text.contains("CLOSED"), "{text}");
    assert!(!text.contains(" targets: "), "no summary: {text}");
    assert_eq!(sockets(&two.world), Vec::<String>::new());
    assert!(!listening(two.port));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_clean_up_goes_on_past_what_cannot_be_removed() {
    let two = two();
    let running = run(&two.world.env, all(), |_| {});
    running.ready().await;
    for at in 0..6 {
        std::fs::write(two.world.state(&format!("s/a-extra-{at}")), "x").expect("a file");
        std::fs::create_dir_all(two.world.state(&format!("s/z-extra-{at}/inner"))).expect("a folder");
    }
    let file = two.world.state("session/session.json");
    std::fs::remove_file(&file).expect("removed");
    std::fs::create_dir_all(format!("{file}/inner")).expect("a folder");
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(!listening(two.port));
    let left = sockets(&two.world);
    assert!(left.iter().all(|name| name.starts_with("z-extra-")), "{left:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_audit_log_that_cannot_be_written_does_not_stop_the_session() {
    let two = two();
    std::fs::create_dir_all(two.world.state("logs/audit.log")).expect("a folder");
    let running = run(&two.world.env, only("ssh", "web1"), |_| {});
    running.ready().await;
    assert!(rows(&running.err.text()).contains(&"ssh UP web1 web box 1 rule".to_owned()));
    assert!(two.world.session().is_some());
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(err.contains("CLOSED"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_whose_proxy_is_gone_is_down() {
    let mut two = two();
    two.world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    let mut options = only("kubernetes", "lab");
    options.verbose = true;
    let running = run(&two.world.env, options, |_| {});
    running.ready().await;
    let recorded = std::fs::read_to_string(two.world.state("s/kube-lab.pid")).expect("the pid file");
    let pid = js::parse(&recorded).expect("JSON")["pid"].as_u64().expect("a pid");
    // SAFETY: the stand-in proxy that this start began.
    unsafe { libc::kill(i32::try_from(pid).expect("a pid"), libc::SIGKILL) };
    row(&running, "kube lab DOWN proxy is not answering").await;
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_health_check_runs_discards_its_result() {
    let mut two = two();
    let checking = two.world.folder.at("checking");
    let running = {
        two.world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
        two.world.env.insert("KSPROXY_FAKE_CHECKING".into(), checking.clone());
        run(&two.world.env, only("ssh", "web1"), |_| {})
    };
    running.ready().await;
    std::fs::remove_file(&checking).ok();
    // The connection is gone, so the check that runs would say DOWN.
    std::fs::remove_file(two.world.state("s/ssh-web1")).expect("lost");
    until("a check", || std::path::Path::new(&checking).exists()).await;
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(!err.contains("DOWN"), "{err}");
    assert!(rows(&err).contains(&"-- session CLOSING Ctrl-C".to_owned()), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lines_of_a_call_are_cut_at_the_width_of_the_stream_read_again_for_each() {
    let mut two = two::two_with(&["cat ..."]);
    two.world.env.insert("NO_COLOR".into(), "1".into());
    let out = Arc::new(Watched::default());
    out.columns.store(53, Ordering::SeqCst);
    let stream = out.clone();
    let running = run(&two.world.env, only("ssh", "web1"), |host| host.io.stdout = stream);
    let calls = || -> Vec<String> {
        let parts = out.text().replace("\u{1b}[", "\n\u{1b}[");
        parts
            .lines()
            .map(plain)
            .filter(|line| line.contains("  ssh   web1        ok "))
            .collect()
    };
    until("the session", || out.text().contains("Ctrl-C closes")).await;
    for wide in [53, 83] {
        out.columns.store(wide, Ordering::SeqCst);
        let before = calls().len();
        call(
            &two.world,
            "ssh_exec",
            json!({ "server": "web1", "command": "cat /dev/null" }),
        )
        .await;
        until("the line", || calls().len() > before).await;
    }
    running.signals.send(Signal::Interrupt);
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    let lines = calls();
    assert_eq!(lines[0].chars().count(), 53, "{lines:?}");
    assert!(lines[0].ends_with('…'), "{lines:?}");
    assert!(lines[1].ends_with("cat /dev/null"), "{lines:?}");
    assert!(
        rows(&err).contains(&"-- session CLOSED 2 calls: 2 ok, 0 failed, 0 denied".to_owned()),
        "{err}"
    );
}

// A line without the codes that move the cursor and colour.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => while chars.next().is_some_and(|c| !c.is_ascii_alphabetic()) {},
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}
