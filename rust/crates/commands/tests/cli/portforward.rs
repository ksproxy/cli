//! test/portforward-cli.test.js. The ports themselves, their connections and their states are the part start
//! (`owner_ports`); here the command: its arguments, what it chooses, its lines, its log, its folders and its end.

use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ksp_base::answers::{self, Thrown};
use ksp_base::stand_ins::StandInStore;
use ksp_base::traits::{Boxed, OwnerTerminal as _};
use ksp_commands::portforward_cli::{
    ALL_OR_NAMES, LEAVE_RUNNING, NAMES_OF_ONE, NEEDS_TERMINAL, NONE_HERE, NOTHING_ANYWHERE, NOTHING_OPENED, PORT_GONE,
    not_here, parse_portforward_args, port_in_use,
};
use ksp_commands::run_with;
use ksp_inventory::select::Item;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::Picker;
use serde_json::{Value, json};

use crate::common::{Keep, World, host, kinds};
use crate::doctor::until;
use crate::vault::lock;

const SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh");
const NAMES: [&str; 3] = ["cache-route", "orders", "billing"];

#[test]
fn the_recorded_answers_of_the_arguments() {
    let count = answers::check("portforward-cli", "NOT_HERE", |a| {
        Ok::<_, Thrown>(not_here(a[0].as_str().unwrap()).into())
    });
    assert!(count >= 8, "{count}");
    let kinds = kinds();
    let count = answers::check("portforward-cli", "parsePortforwardArgs", |a| {
        let words: Vec<String> = a[0]
            .as_array()
            .unwrap()
            .iter()
            .map(|word| word.as_str().unwrap().to_owned())
            .collect();
        // Infinity, with --all-projects.
        let count = a[1]
            .as_u64()
            .map_or(usize::MAX, |count| usize::try_from(count).unwrap());
        Ok::<_, Thrown>(match parse_portforward_args(&words, &kinds, count) {
            Ok(parsed) => json!({"all": parsed.all, "names": parsed.names}),
            Err(error) => json!({"error": error}),
        })
    });
    assert!(count >= 15, "{count}");
    let count = answers::check("portforward-cli", "portInUse", |a| {
        Ok::<_, Thrown>(port_in_use(u16::try_from(a[0].as_u64().unwrap()).unwrap()).into())
    });
    assert!(count >= 1, "{count}");
}

// Ports of this machine that nothing holds now, each another one.
fn free_ports(count: usize) -> Vec<u16> {
    let held: Vec<TcpListener> = (0..count).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
    held.iter().map(|one| one.local_addr().unwrap().port()).collect()
}

struct Bench {
    world: World,
    ports: Vec<u16>,
    // The ports are held until a run takes over, so that no other test of the machine gets them meanwhile.
    held: Mutex<Vec<Option<TcpListener>>>,
}

impl std::ops::Deref for Bench {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Bench {
    // Three ports for yourself: through the target web1 and through two new servers; and one that a target uses.
    fn new() -> Bench {
        let mut world = World::new();
        let env = &mut world.env;
        env.insert("KSPROXY_SSH".into(), SSH.into());
        env.insert("KSPROXY_FAKE_LOG".into(), format!("{}/ssh.log", world.base));
        env.insert("NO_COLOR".into(), "1".into());
        let held: Vec<TcpListener> = (0..3).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
        let ports = held.iter().map(|one| one.local_addr().unwrap().port()).collect();
        let held = Mutex::new(held.into_iter().map(Some).collect());
        let bench = Bench { world, ports, held };
        bench.inventory(bench.forwards());
        bench
    }

    fn forwards(&self) -> Value {
        json!({
            "targets": {"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]},
            "portforwards": {"ssh": [
                {"name": "cache-route", "target": "web1", "to": "cache1.example.com:6379", "localPort": self.ports[0], "description": "the cache"},
                {"name": "orders", "host": "bastion1.example.com", "to": "db1.example.com:5432", "localPort": self.ports[1]},
                {"name": "billing", "host": "bastion2.example.com", "to": "db2.example.com:5432", "localPort": self.ports[2]},
                {"name": "plain", "target": "web1", "to": "192.0.2.40:6379"},
            ]},
        })
    }

    fn folders(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.at("st")).into_iter().flatten().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        names.filter(|name| name.starts_with("f-")).collect()
    }

    // The port entries of the access log: event and port.
    fn entries(&self) -> Vec<String> {
        let log = std::fs::read_to_string(self.at("st/logs/audit.log")).unwrap_or_default();
        log.lines()
            .map(|line| ksp_base::js::parse(line).unwrap())
            .filter(|entry| {
                entry["event"]
                    .as_str()
                    .is_some_and(|event| event.starts_with("portforward_"))
            })
            .inspect(|entry| {
                assert_eq!(entry["pid"], std::process::id());
                assert!(entry["ts"].is_string());
            })
            .map(|entry| {
                format!(
                    "{} {}",
                    entry["event"].as_str().unwrap(),
                    entry["port"].as_str().unwrap()
                )
            })
            .collect()
    }

    fn start(&self, args: &[&str]) -> Run {
        self.start_with(args, Set::default())
    }

    // The listener of a port of `ports`, for a test that keeps the port busy.
    fn hold(&self, at: usize) -> TcpListener {
        lock(&self.held)[at].take().expect("the port is still held")
    }

    fn start_with(&self, args: &[&str], set: Set) -> Run {
        lock(&self.held).clear();
        let out = Arc::new(Keep::default());
        let err = Arc::new(Keep::default());
        let signals = ProcessSignals::listen().unwrap();
        let mut made = host(out.clone(), err.clone());
        made.read_store = Some(Arc::new(StandInStore::default()));
        made.signals = Some(signals.clone());
        made.input_tty = Some(!set.no_terminal);
        made.picker = set.picker;
        let mut words = vec!["portforward".to_owned()];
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

    // A run that ends by itself: the code, standard output and standard error.
    async fn whole(&self, args: &[&str], set: Set) -> (i32, String, String) {
        self.start_with(args, set).end().await
    }
}

#[derive(Default)]
struct Set {
    no_terminal: bool,
    picker: Option<Arc<dyn Picker>>,
}

struct Run {
    signals: ProcessSignals,
    out: Arc<Keep>,
    err: Arc<Keep>,
    done: tokio::task::JoinHandle<i32>,
}

impl Run {
    fn err(&self) -> String {
        lock(&self.err.text).clone()
    }

    async fn opened(&self) {
        until("the ports to be open", || {
            assert!(!self.done.is_finished(), "{}", self.err());
            lock(&self.out.text).contains(LEAVE_RUNNING)
        })
        .await;
    }

    async fn end(self) -> (i32, String, String) {
        until("the run to end", || self.done.is_finished()).await;
        let code = self.done.await.unwrap();
        let out = lock(&self.out.text).clone();
        let err = lock(&self.err.text).clone();
        (code, out, err)
    }

    async fn stop(self, signal: Signal) -> (i32, String, String) {
        self.signals.send(signal);
        self.end().await
    }
}

// Whether a line of `text` is the row of this kind, status and name, and ends with `last`.
fn has_row(text: &str, kind: &str, status: &str, name: &str, last: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split(' ').filter(|word| !word.is_empty());
        let start = [words.next(), words.next(), words.next()] == [Some(kind), Some(status), Some(name)];
        start && line.ends_with(last)
    })
}

struct Answer {
    picked: Option<Vec<usize>>,
    asked: Mutex<Vec<(String, Vec<String>)>>,
    nothing: AtomicBool,
}

impl Picker for Answer {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let shown = items
            .iter()
            .map(|item| format!("{}|{}", item.label, item.hint.as_deref().unwrap_or_default()))
            .collect();
        lock(&self.asked).push((title.to_owned(), shown));
        self.nothing.store(true, Ordering::SeqCst);
        Box::pin(async { Ok(self.picked.clone()) })
    }
}

fn answer(picked: Option<Vec<usize>>) -> Arc<Answer> {
    Arc::new(Answer {
        picked,
        asked: Mutex::default(),
        nothing: AtomicBool::new(false),
    })
}

fn picking(answer: &Arc<Answer>) -> Set {
    Set {
        picker: Some(answer.clone()),
        ..Set::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_error_is_2_with_the_usage_and_the_input_must_be_a_terminal() {
    let w = Bench::new();
    for (args, text) in [
        (&["--kube", "lab"][..], not_here("--kube")),
        (&["--project", "default,ops", "billing"], NAMES_OF_ONE.to_owned()),
        (&["--all", "billing"], ALL_OR_NAMES.to_owned()),
    ] {
        let (code, _, err) = w.whole(args, Set::default()).await;
        assert_eq!(code, 2, "{args:?}");
        assert!(err.starts_with(&format!("{text}\nUsage: ksproxy <command>")), "{err}");
        assert!(
            err.contains("\n  portforward [--project a,b | --all-projects] [--all | NAME...]\n"),
            "{err}"
        );
    }
    for args in [&["--all"][..], &["billing"], &[]] {
        let set = Set {
            no_terminal: true,
            ..Set::default()
        };
        let (code, out, err) = w.whole(args, set).await;
        assert_eq!((code, out, err), (1, String::new(), format!("{NEEDS_TERMINAL}\n")));
    }
    assert!(!w.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn all_opens_each_port_for_yourself_logs_each_open_and_close_and_leaves_nothing() {
    let w = Bench::new();
    let run = w.start(&["--all"]);
    run.opened().await;
    let err = run.err();
    assert!(err.starts_with("KIND  STATUS"), "{err}");
    let at = |port: usize| format!("127.0.0.1:{}", w.ports[port]);
    assert!(has_row(&err, "fwd", "UP", "cache-route", &at(0)), "{err}");
    assert!(has_row(&err, "fwd", "UP", "orders", &at(1)), "{err}");
    assert!(has_row(&err, "fwd", "UP", "billing", &at(2)), "{err}");
    assert!(err.contains("\n3 ports: 3 up\n"), "{err}");
    assert!(!err.contains("plain") && !err.contains("SKIPPED"), "{err}");
    for port in &w.ports {
        TcpStream::connect(("127.0.0.1", *port)).unwrap();
    }
    // Its own folder, nothing in the folders of the project.
    assert_eq!(w.folders().len(), 1);
    assert!(!w.exists("st/session") && !w.exists("st/s"));
    let opens: Vec<String> = NAMES.iter().map(|name| format!("portforward_open {name}")).collect();
    assert_eq!(w.entries(), opens);
    let (code, out, err) = run.stop(Signal::Interrupt).await;
    assert_eq!((code, out), (0, format!("{LEAVE_RUNNING}\n")), "{err}");
    let lines: Vec<&str> = err.trim_end_matches('\n').split('\n').collect();
    let [.., closing, closed] = lines[..] else {
        panic!("{err}")
    };
    assert!(
        closing.contains(" --    session") && closing.ends_with("Ctrl-C") && closing.contains(" CLOSING "),
        "{err}"
    );
    assert!(
        closed.contains(" CLOSED ") && closed.ends_with("3 ports closed"),
        "{err}"
    );
    let closes = NAMES.iter().map(|name| format!("portforward_close {name}"));
    assert_eq!(w.entries(), opens.iter().cloned().chain(closes).collect::<Vec<_>>());
    for hidden in ["bastion1", "bastion2", "db1.example", "cache1"] {
        assert!(!err.contains(hidden), "{hidden} on the screen");
        assert!(!w.read("st/logs/audit.log").contains(hidden), "{hidden} in the log");
    }
    assert_eq!(w.folders(), Vec::<String>::new());
    for port in &w.ports {
        assert!(TcpStream::connect(("127.0.0.1", *port)).is_err(), "{port}");
    }
    let log = w.run(&["log", "-n", "20"]).await;
    let pid = std::process::id();
    assert!(
        has_row(&log.out, "fwd", "billing", "OPEN", "") || log.out.contains(&format!("ksproxy portforward, pid {pid}")),
        "{}",
        log.out
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn names_open_only_those_and_a_wrong_name_stops_before_anything_opens() {
    let w = Bench::new();
    for (name, text) in [
        (
            "nope",
            format!(
                "unknown portforward target \"nope\"; known portforward targets: {}",
                NAMES.join(", ")
            ),
        ),
        (
            "plain",
            "portforward \"plain\" has no localPort, so it opens with the target that uses it".to_owned(),
        ),
    ] {
        let (code, _, err) = w.whole(&["orders", name], Set::default()).await;
        assert_eq!((code, err), (1, format!("{text}\n")));
    }
    let run = w.start(&["orders"]);
    run.opened().await;
    let err = run.err();
    assert!(has_row(&err, "fwd", "UP", "orders", ""), "{err}");
    assert!(!err.contains("billing") && !err.contains("cache-route"), "{err}");
    assert!(TcpStream::connect(("127.0.0.1", w.ports[2])).is_err());
    let (code, _, err) = run.stop(Signal::Terminate).await;
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains("terminated\n") && err.ends_with("1 port closed\n"),
        "{err}"
    );
    assert_eq!(w.folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_asks_with_the_ports_for_yourself_and_nothing_picked_opens_nothing() {
    let w = Bench::new();
    let picked = answer(Some(vec![1]));
    let run = w.start_with(&[], picking(&picked));
    run.opened().await;
    let asked = lock(&picked.asked).clone();
    assert_eq!(
        asked,
        [(
            "Which ports for yourself?".to_owned(),
            vec![
                "cache-route|the cache".to_owned(),
                "orders|".to_owned(),
                "billing|".to_owned()
            ]
        )]
    );
    let err = run.err();
    assert!(has_row(&err, "fwd", "UP", "orders", ""), "{err}");
    assert!(!err.contains("billing"), "{err}");
    let (code, _, err) = run.stop(Signal::HangUp).await;
    assert_eq!(code, 0);
    assert!(err.contains("terminal closed\n"), "{err}");
    for left in [Some(Vec::new()), None] {
        let (code, _, err) = w.whole(&[], picking(&answer(left))).await;
        assert_eq!((code, err.as_str()), (1, "nothing selected\n"));
    }
    assert_eq!(w.folders(), Vec::<String>::new());
    // An access log that cannot be written stops nothing.
    std::fs::remove_dir_all(w.at("st/logs")).unwrap();
    w.put("st/logs", "");
    let run = w.start(&["orders"]);
    run.opened().await;
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
    assert_eq!(w.read("st/logs"), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn several_projects_name_the_rows_and_one_without_ports_is_left_out_or_stops() {
    let w = Bench::new();
    w.project(
        "ops",
        json!({"ssh": [{"name": "box", "host": "box.example.com", "allow": ["uptime"]}]}),
    );
    let run = w.start(&["--all-projects", "--all"]);
    run.opened().await;
    let err = run.err();
    assert!(err.starts_with("[ops] nothing to open: left out\n"), "{err}");
    assert!(has_row(&err, "fwd", "UP", "default/orders", ""), "{err}");
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
    let (code, _, err) = w.whole(&["--project", "default,ops", "--all"], Set::default()).await;
    assert_eq!((code, err), (1, format!("[ops] {NONE_HERE}\n")));
    // The picker asks for each project, with its prefix; one that is left stops the command.
    let left = answer(None);
    let (code, _, err) = w.whole(&["--all-projects"], picking(&left)).await;
    assert_eq!((code, err.as_str()), (1, "[default] nothing selected\n"));
    assert_eq!(lock(&left.asked)[0].0, "[default] Which ports for yourself?");
    assert_eq!(lock(&left.asked).len(), 1);
    // With --all-projects, nothing picked in a project leaves it out; none left is an error.
    let (code, _, err) = w.whole(&["--all-projects"], picking(&answer(Some(Vec::new())))).await;
    assert_eq!(
        (code, err),
        (
            1,
            format!("[default] nothing to open: left out\n[ops] nothing to open: left out\n{NOTHING_ANYWHERE}\n")
        )
    );
    let (code, _, err) = w.whole(&["--project", "ops", "--all"], Set::default()).await;
    assert_eq!((code, err), (1, format!("{NONE_HERE}\n")));
    w.put("cfg/projects/ops.json", "{\"portforwards\": 1}");
    let (code, _, err) = w.whole(&["--all-projects", "--all"], Set::default()).await;
    assert_eq!(code, 1);
    assert!(err.starts_with("[ops] "), "{err}");
    assert_eq!(w.folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_something_holds_or_another_project_names_is_skipped() {
    let w = Bench::new();
    let held = w.hold(1);
    // Alone: nothing could be opened.
    let (code, out, err) = w.whole(&["orders"], Set::default()).await;
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(
        has_row(&err, "fwd", "SKIPPED", "orders", &port_in_use(w.ports[1])),
        "{err}"
    );
    assert!(err.ends_with(&format!("{NOTHING_OPENED}\n")), "{err}");
    // A port that is busy is skipped before its route opens: no ssh connects for it.
    assert_eq!(w.masters_log(), "", "{err}");
    let first = w.start(&["orders", "cache-route"]);
    first.opened().await;
    assert!(has_row(
        &first.err(),
        "fwd",
        "SKIPPED",
        "orders",
        &port_in_use(w.ports[1])
    ));
    w.project("ops", json!({"portforwards": {"ssh": [{"localPort": w.ports[2]}]}}));
    // Two at once: each its own folder and its own routes.
    drop(held);
    let second = w.start(&["orders", "cache-route", "billing"]);
    second.opened().await;
    let err = second.err();
    let other = format!(
        "port {} is also used by project ops; give each project its own port",
        w.ports[2]
    );
    assert!(has_row(&err, "fwd", "SKIPPED", "billing", &other), "{err}");
    assert!(
        has_row(&err, "fwd", "SKIPPED", "cache-route", &port_in_use(w.ports[0])),
        "{err}"
    );
    assert!(has_row(&err, "fwd", "UP", "orders", ""), "{err}");
    assert_eq!(w.folders().len(), 2);
    assert_eq!(second.stop(Signal::Interrupt).await.0, 0);
    TcpStream::connect(("127.0.0.1", w.ports[0])).expect("the first still runs");
    assert_eq!(first.stop(Signal::Interrupt).await.0, 0);
    assert_eq!(w.folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_that_stops_answering_is_down_and_up_again_once_it_answers() {
    let mut w = Bench::new();
    let once = w.at("check-once");
    w.world.env.insert("KSPROXY_FAKE_CHECKONCE".into(), once.clone());
    w.world.env.insert("KSPROXY_HEALTH_MS".into(), "100".into());
    let run = w.start(&["orders"]);
    run.opened().await;
    w.put("check-once", "");
    until("the DOWN line", || run.err().contains(" DOWN ")).await;
    let down = run.err();
    assert!(
        down.lines()
            .any(|line| line.contains(" DOWN ") && line.ends_with(PORT_GONE)),
        "{down}"
    );
    until("the UP line", || run.err().contains("its route answers again\n")).await;
    TcpStream::connect(("127.0.0.1", w.ports[1])).unwrap();
    // One open row in the log, however often the port is up.
    assert_eq!(w.entries(), ["portforward_open orders"]);
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
    assert_eq!(w.folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_while_a_route_opens_ends_at_once_with_0_and_opens_no_other_project() {
    let mut w = Bench::new();
    let wait = w.at("master-wait");
    w.put("master-wait", "");
    w.world.env.insert("KSPROXY_FAKE_MASTERWAIT".into(), wait.clone());
    let pids = w.at("pids");
    w.world.env.insert("KSPROXY_FAKE_PIDLOG".into(), pids);
    let ports = free_ports(1);
    w.project(
        "ops",
        json!({"portforwards": {"ssh": [{"name": "ops-db", "host": "bastion3.example.com", "to": "192.0.2.50:5432", "localPort": ports[0]}]}}),
    );
    let run = w.start(&["--all-projects", "--all"]);
    until("the ssh to wait", || {
        !std::fs::read_to_string(w.at("pids")).unwrap_or_default().is_empty()
    })
    .await;
    run.signals.send(Signal::Interrupt);
    std::fs::remove_file(&wait).unwrap();
    let (code, out, err) = run.end().await;
    assert_eq!((code, out.as_str()), (0, ""), "{err}");
    assert!(err.contains("Ctrl-C\n") && err.ends_with("0 ports closed\n"), "{err}");
    assert!(!err.contains("ops-db"), "{err}");
    assert!(TcpStream::connect(("127.0.0.1", w.ports[0])).is_err());
    assert_eq!(w.entries(), Vec::<String>::new());
    assert_eq!(w.folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_output_that_is_closed_stops_the_run_with_0() {
    let w = Bench::new();
    lock(&w.held).clear();
    let out = Arc::new(Closed);
    let mut made = host(Arc::default(), Arc::default());
    made.io.stdout = out;
    made.read_store = Some(Arc::new(StandInStore::default()));
    made.input_tty = Some(true);
    let words = ["portforward", "--all"].map(str::to_owned).to_vec();
    assert_eq!(run_with(words, w.env.clone(), made).await, 0);
    assert_eq!(w.folders(), Vec::<String>::new());
}

struct Closed;

impl ksp_start::io::Stream for Closed {
    fn write(&self, _: &str) -> std::io::Result<()> {
        Err(std::io::ErrorKind::BrokenPipe.into())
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

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_path_that_is_too_long_stops_before_anything_opens() {
    let mut w = Bench::new();
    let deep = w.at(&"d".repeat(90));
    w.world.env.insert("KSPROXY_STATE_DIR".into(), deep.clone());
    let (code, _, err) = w.whole(&["--all"], Set::default()).await;
    assert_eq!(code, 1);
    assert!(err.starts_with("socket path too long ("), "{err}");
    assert!(
        err.contains("/s/") && err.ends_with("; set KSPROXY_STATE_DIR to a shorter directory\n"),
        "{err}"
    );
    let left = std::fs::read_dir(&deep).unwrap().flatten();
    assert!(
        left.map(|one| one.file_name())
            .all(|name| !name.to_string_lossy().starts_with("f-"))
    );
    assert!(w.masters_log().is_empty());
}

impl Bench {
    fn masters_log(&self) -> String {
        let log = std::fs::read_to_string(self.at("ssh.log")).unwrap_or_default();
        log.lines().filter(|line| line.contains("-M|")).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_that_others_can_write_is_refused_before_anything_opens() {
    let w = Bench::new();
    w.chmod("cfg/inventory.json", 0o606);
    let (code, out, err) = w.whole(&["--all"], Set::default()).await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.starts_with("the inventory can be changed by other users"), "{err}");
    assert!(!w.exists("st"));
    w.chmod("cfg/inventory.json", 0o600);
    w.put("known_hosts", "");
    w.chmod("known_hosts", 0o606);
    let mut inventory = w.forwards();
    inventory["targets"]["ssh"][0]["options"] = json!([format!("UserKnownHostsFile={}", w.at("known_hosts"))]);
    w.inventory(inventory);
    let (code, _, err) = w.whole(&["--all"], Set::default()).await;
    assert_eq!(code, 1);
    assert!(
        err.starts_with("a file that the inventory names can be changed by other users, so it is not used:\n"),
        "{err}"
    );
    assert!(!w.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_cluster_of_the_port_forwards_is_tried_and_skipped_when_its_proxy_does_not_start() {
    let mut w = Bench::new();
    w.world
        .env
        .insert("KSPROXY_KUBECTL".into(), "/nonexistent/kubectl".into());
    w.put("kube.yaml", "apiVersion: v1\n");
    let ports = free_ports(2);
    w.inventory(json!({"portforwards": {
        "ssh": [{"name": "orders", "host": "bastion1.example.com", "to": "db1.example.com:5432", "localPort": ports[0]}],
        "kubernetes": [{"name": "svc", "kubeconfig": w.at("kube.yaml"), "to": "db.shop.svc:5432", "localPort": ports[1]}],
    }}));
    let run = w.start(&["--all"]);
    run.opened().await;
    let err = run.err();
    assert!(has_row(&err, "fwd", "UP", "orders", ""), "{err}");
    assert!(err.contains("SKIPPED") && err.contains("svc"), "{err}");
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
    assert_eq!(w.folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_killed_run_left_is_cleaned_before_the_ports_open() {
    let w = Bench::new();
    w.put(
        "st/f-gone01/owner.json",
        "{\"pid\": 1073741824, \"processStartedAt\": null}",
    );
    w.put("st/f-gone01/s/ssh-web1", "");
    let run = w.start(&["--all"]);
    run.opened().await;
    assert!(!w.exists("st/f-gone01"), "{}", run.err());
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_end_each_shared_connection_is_closed_and_no_program_gets_a_credential_variable() {
    let mut w = Bench::new();
    w.world
        .env
        .insert("CACHE_PASSWORD".into(), "Qcache-S3CR3T-value".into());
    let env_file = w.at("ssh-env");
    w.world.env.insert("KSPROXY_FAKE_ENV".into(), env_file);
    let mut inventory = w.forwards();
    inventory["targets"]["redis"] =
        json!([{"name": "cache", "host": "192.0.2.31", "passwordEnv": "CACHE_PASSWORD", "allow": ["PING"]}]);
    w.inventory(inventory);
    let run = w.start(&["orders"]);
    run.opened().await;
    let given = w.read("ssh-env");
    assert!(given.contains("PATH=") && !given.contains("Qcache"), "{given}");
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
    let log = w.read("ssh.log");
    assert!(log.lines().any(|line| line.contains("|-O|exit|")), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_a_question_of_the_terminal_too() {
    let w = Bench::new();
    lock(&w.held).clear();
    let terminal = crate::common::no_terminal();
    let signals = ProcessSignals::listen().unwrap();
    let out = Arc::new(Keep::default());
    let mut made = host(out.clone(), Arc::default());
    made.terminal = Some(terminal.clone());
    made.signals = Some(signals.clone());
    made.read_store = Some(Arc::new(StandInStore::default()));
    made.input_tty = Some(true);
    let words = ["portforward", "orders"].map(str::to_owned).to_vec();
    let done = tokio::spawn(run_with(words, w.env.clone(), made));
    until("the ports to be open", || lock(&out.text).contains(LEAVE_RUNNING)).await;
    assert!(!terminal.stopped());
    signals.send(Signal::Interrupt);
    assert_eq!(done.await.unwrap(), 0);
    assert!(terminal.stopped());
}

#[tokio::test(flavor = "multi_thread")]
async fn portforward_ends_only_once_each_shared_connection_is_closed() {
    let mut w = Bench::new();
    let wait = w.at("exit-wait");
    w.put("exit-wait", "");
    w.world.env.insert("KSPROXY_FAKE_EXITWAIT".into(), wait.clone());
    let run = w.start(&["orders"]);
    run.opened().await;
    run.signals.send(Signal::Interrupt);
    until("the close", || w.read("ssh.log").contains("|-O|exit|")).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!run.done.is_finished(), "{}", run.err());
    std::fs::remove_file(&wait).unwrap();
    assert_eq!(run.end().await.0, 0);
}

// Every program of a run, the clean-up of what a killed run left too, gets no credential variable of any file.
#[tokio::test(flavor = "multi_thread")]
async fn the_programs_and_the_clean_up_get_no_credential_variable() {
    let mut w = Bench::new();
    let names = w.at("names");
    w.world.env.insert("KSPROXY_FAKE_NAMES".into(), names);
    w.world.env.insert("CACHE_PASSWORD".into(), "Qcache-S3CR3T".into());
    w.world.env.insert("OTHER_PASSWORD".into(), "Qother-S3CR3T".into());
    let mut inventory = w.forwards();
    inventory["targets"]["redis"] =
        json!([{"name": "cache", "host": "192.0.2.31", "passwordEnv": "CACHE_PASSWORD", "allow": ["PING"]}]);
    w.inventory(inventory);
    w.project("ops", json!({"ssh": [{"name": "web9", "host": "web9.example.com", "allow": ["uptime"], "passwordEnv": "OTHER_PASSWORD"}]}));
    w.put(
        "st/f-gone01/owner.json",
        "{\"pid\": 1073741824, \"processStartedAt\": null}",
    );
    w.put("st/f-gone01/s/ssh-web1", "");
    let run = w.start(&["orders"]);
    run.opened().await;
    assert_eq!(run.stop(Signal::Interrupt).await.0, 0);
    let given = w.read("names");
    assert!(
        given
            .lines()
            .any(|line| line.starts_with("-- ") && line.contains("f-gone01")),
        "the clean-up ran no ssh: {given}"
    );
    for credential in ["CACHE_PASSWORD", "OTHER_PASSWORD"] {
        assert!(
            !given.lines().any(|line| line == credential),
            "a program got {credential}: {given}"
        );
    }
}

// Ctrl-C ends a wait for a program of the run at once: the kubectl of a cluster that does not start.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_ends_a_cluster_that_does_not_start() {
    let mut w = Bench::new();
    let started = w.at("started");
    w.put("kube.yaml", "apiVersion: v1\n");
    let ports = free_ports(1);
    let kubectl = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/slow-kubectl.sh");
    w.world.env.insert("KSPROXY_KUBECTL".into(), kubectl.into());
    w.world.env.insert("KSPROXY_FAKE_STARTED".into(), started.clone());
    w.inventory(json!({"portforwards": {"kubernetes": [
        {"name": "svc", "kubeconfig": w.at("kube.yaml"), "to": "db.shop.svc:5432", "localPort": ports[0]},
    ]}}));
    let run = w.start(&["--all"]);
    until("the program", || std::path::Path::new(&started).exists()).await;
    run.signals.send(Signal::Interrupt);
    let (code, _, err) = run.end().await;
    assert_eq!(code, 0, "{err}");
    assert!(err.ends_with("0 ports closed\n"), "{err}");
}
