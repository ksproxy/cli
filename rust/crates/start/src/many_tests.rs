//! test/start-many*.test.js and kind-live-projects.test.js, the cases that `startMany` decides itself, with a stand-in
//! for the start of one project (CASES-rows.md).

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::Object;
use ksp_base::traits::Boxed;
use ksp_base::{Env, paths, session};
use ksp_inventory::select::Item;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::*;
use crate::screen_host::ScreenHost;
use crate::signals::{ProcessSignals, Signal};
use crate::targets::Picker;
use ksp_base::js;
use ksp_base::opening_line::Exclusive;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{OwnerTerminal, Turn};
use ksp_secrets::vault_access::VaultAccess;
use ksp_wire::log_format::Format;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use tokio::sync::{broadcast, watch};

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("no answer")
}

type OnWrite = Box<dyn FnMut(&str) + Send>;

#[derive(Default)]
struct Text {
    text: Mutex<String>,
    closed: AtomicBool,
    // Run at every write, with what is written, before it is kept.
    on_write: Mutex<Option<OnWrite>>,
}

impl Text {
    fn text(&self) -> String {
        self.text.lock().unwrap().clone()
    }
}

impl Stream for Text {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        if let Some(hook) = self.on_write.lock().unwrap().as_mut() {
            hook(text);
        }
        self.text.lock().unwrap().push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        Some(77)
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

#[test]
fn a_line_stream_writes_whole_lines_with_the_prefix() {
    let real = Arc::new(Text::default());
    let stream = LineStream::new(real.clone(), "[shop] ".into());
    stream.write("one\ntw").unwrap();
    assert_eq!(real.text(), "[shop] one\n");
    stream.write("o").unwrap();
    assert_eq!(real.text(), "[shop] one\n");
    stream.write("\nthree\n\n").unwrap();
    let four = "[shop] one\n[shop] two\n[shop] three\n[shop] \n";
    assert_eq!(real.text(), four);
    stream.flush().unwrap();
    assert_eq!(real.text(), four, "nothing waits");
    stream.write("last").unwrap();
    stream.flush().unwrap();
    assert!(real.text().ends_with("[shop] last\n"));
    assert_eq!(
        (stream.is_tty(), stream.columns(), stream.rows(), stream.device()),
        (false, Some(77), None, None)
    );
    real.closed.store(true, Ordering::SeqCst);
    assert!(stream.write("gone\n").is_err());
}

struct World {
    folder: String,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn ssh(name: &str) -> Value {
    json!({"ssh": [{"name": name, "host": "web1.example.com", "description": format!("{name} box"),
        "allow": ["uptime"]}]})
}

// The inventories of `projects`, None the default one.
fn world(projects: &[(Option<&str>, Value)]) -> World {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = format!("/tmp/ksm-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
    std::fs::create_dir_all(format!("{folder}/c/projects")).unwrap();
    let folder = std::fs::canonicalize(folder).unwrap().to_str().unwrap().to_owned();
    for (project, inventory) in projects {
        let file = match project {
            Some(name) => format!("{folder}/c/projects/{name}.json"),
            None => format!("{folder}/c/inventory.json"),
        };
        let text = match inventory {
            Value::String(text) => text.clone(),
            _ => js::stringify(inventory),
        };
        std::fs::write(file, text).unwrap();
    }
    // Only the owner may change an inventory.
    let env = [
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("HOME", folder.clone()),
        ("KSPROXY_STATE_DIR", format!("{folder}/s")),
        ("KSPROXY_CONFIG_DIR", format!("{folder}/c")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    World { folder, env }
}

fn live(w: &World, project: Option<&str>) {
    let dir = paths::session_dir(&paths::with_project(&w.env, project)).unwrap();
    paths::ensure_dir(&dir).unwrap();
    let file = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-05T00:00:00.000Z",
        "targets": []});
    session::write_session(&dir, &file).unwrap();
}

/// What the stand-in for the start of a project does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Does {
    /// Writes a row, is ready, waits for a stop.
    Runs,
    /// Opens nothing and ends on its own, never ready.
    Empty,
    /// Opens, is ready and ends on its own.
    Ends,
    Rejects,
    Panics,
    /// As `Runs`, with 1 as its code.
    Fails,
}

/// What a session was given.
struct Given {
    project: Option<String>,
    label: String,
    several: bool,
    named: Named,
    all: bool,
    log_names: Vec<String>,
    credentials: Vec<String>,
    vault: bool,
    // What the start of a project got of what the run shares.
    ca_files: usize,
    trusted: usize,
    every_ready: watch::Receiver<bool>,
    terminal: Arc<dyn OwnerTerminal>,
    store: Option<Arc<VaultAccess>>,
}

#[derive(Default)]
struct Stand {
    does: Mutex<HashMap<String, Does>>,
    // A session named here waits for its release before it does anything.
    held: Mutex<HashMap<String, Arc<Notify>>>,
    given: Mutex<Vec<Given>>,
    reasons: Mutex<Vec<String>>,
    order: Mutex<Vec<String>>,
}

impl Stand {
    fn hold(&self, name: &str) -> Arc<Notify> {
        let release = Arc::new(Notify::new());
        self.held.lock().unwrap().insert(name.into(), release.clone());
        release
    }
    fn set(&self, name: &str, does: Does) {
        self.does.lock().unwrap().insert(name.into(), does);
    }
}

fn start_of(stand: &Arc<Stand>) -> StartOne {
    let stand = stand.clone();
    Arc::new(move |options, env, host, session| {
        let stand = stand.clone();
        Box::pin(async move { one(stand, options, env, host, session.expect("a session")).await })
    })
}

async fn one(
    stand: Arc<Stand>,
    options: StartOptions,
    env: Env,
    host: Host,
    mut session: Session,
) -> Result<i32, String> {
    let project = paths::project_of(&env)?.map(str::to_owned);
    let name = crate::targets::name_of(project.as_deref()).to_owned();
    stand.given.lock().unwrap().push(Given {
        project: project.clone(),
        label: session.label.clone(),
        several: session.several,
        named: options.named.clone(),
        all: options.all,
        log_names: session.log_names.iter().map(|n| n.target.clone()).collect(),
        credentials: session.all_credentials.clone(),
        vault: session.vault.is_some(),
        ca_files: host.extra_ca_files.len(),
        trusted: session
            .extra_cas
            .as_ref()
            .map_or(0, |trusted| trusted.certificates.len()),
        every_ready: session.every_ready.clone(),
        terminal: host.terminal.clone().expect("a terminal"),
        store: session.vault.clone(),
    });
    assert!(host.rows.is_some() && host.terminal.is_some());
    let held = stand.held.lock().unwrap().get(&name).cloned();
    if let Some(held) = held {
        held.notified().await;
    }
    let does = stand.does.lock().unwrap().get(&name).copied().unwrap_or(Does::Runs);
    let say = |text: &str| host.io.stderr.write(&format!("{text}\n"));
    match does {
        Does::Rejects => return Err("it could not start".into()),
        Does::Panics => panic!("x"),
        _ => {}
    }
    let table = session.table.clone();
    let entry = |event: &str| {
        let entry = json!({"event": event, "kind": "ssh", "target": "web1", "count": "1 rule"});
        entry.as_object().cloned().unwrap_or_default()
    };
    if let Some(table) = &table {
        // Whole lines of the log go past the prefix.
        let rows = host.rows.as_ref().expect("rows");
        if let Some(header) = table.header(None) {
            rows.text(Which::Stderr, &format!("{header}\n"));
        }
        let event = if does == Does::Empty {
            "target_skipped"
        } else {
            "target_up"
        };
        rows.text(
            Which::Stderr,
            &format!("{}\n", table.row(&entry(event), project.as_deref(), None, false)),
        );
    }
    say(&format!("opened {name}")).ok();
    let write = |text: &str| {
        host.rows.as_ref().expect("rows").text(Which::Stderr, text);
    };
    // As start: the clean-up does not wait for its part; only a start that runs on does.
    let finish = async {
        if let Some(table) = &table {
            table.finish(project.as_deref(), &write).await;
        }
    };
    let part_done = || {
        if let Some(table) = &table {
            drop(table.finish(project.as_deref(), &write));
        }
    };
    let code = match does {
        Does::Empty => {
            (session.ended)(false);
            part_done();
            0
        }
        Does::Ends => {
            (session.ready)();
            (session.ended)(true);
            part_done();
            0
        }
        _ => {
            (session.ready)();
            let [mut signals, _] = session.signals.take().expect("the signals");
            let stopped = async {
                loop {
                    tokio::select! {
                        heard = signals.recv() => {
                            if matches!(heard, Ok(Signal::Interrupt | Signal::Terminate | Signal::HangUp)) {
                                return "signal".to_owned();
                            }
                        }
                        reason = session.stop.wait_for(Option::is_some) => {
                            return reason.ok().and_then(|r| r.clone()).unwrap_or_default();
                        }
                    }
                }
            };
            tokio::pin!(stopped);
            tokio::select! {
                () = finish => {}
                reason = &mut stopped => {
                    // As start: a stop that was asked ends the table.
                    if let Some(table) = &table {
                        table.close();
                    }
                    stand.reasons.lock().unwrap().push(format!("{name}: {reason}"));
                    stand.order.lock().unwrap().push(name.clone());
                    // Half a line, which the flush ends.
                    host.io.stdout.write("closing").ok();
                    return Ok(i32::from(does == Does::Fails));
                }
            }
            let reason = stopped.await;
            stand.reasons.lock().unwrap().push(format!("{name}: {reason}"));
            host.io.stdout.write("closing").ok();
            i32::from(does == Does::Fails)
        }
    };
    Ok(code)
}

#[derive(Default)]
struct Picks {
    // The answer of each call, in order; None: cancelled.
    answers: Mutex<VecDeque<Option<Vec<usize>>>>,
    titles: Mutex<Vec<String>>,
}

impl Picker for Picks {
    fn pick<'a>(&'a self, title: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        self.titles.lock().unwrap().push(title.into());
        let answer = self.answers.lock().unwrap().pop_front().flatten();
        Box::pin(async move { Ok(answer) })
    }
}

struct Run {
    out: Arc<Text>,
    err: Arc<Text>,
    signals: ProcessSignals,
    stand: Arc<Stand>,
    done: tokio::task::JoinHandle<Result<i32, String>>,
}

#[derive(Default)]
struct With {
    every: bool,
    all: bool,
    picker: Option<Arc<Picks>>,
    screen: Option<Arc<Screen>>,
    named: Named,
    log_format: Option<Format>,
    web: bool,
    page: Option<OpenPage>,
    ca_files: Vec<CaFile>,
    ask: Option<Arc<dyn Picker>>,
    terminal: Option<Arc<dyn OwnerTerminal>>,
}

fn all() -> With {
    With {
        all: true,
        ..With::default()
    }
}

fn run(w: &World, projects: &[Option<&str>], stand: Arc<Stand>, with: With) -> Run {
    run_as(w, projects, stand, with, None)
}

fn run_as(w: &World, projects: &[Option<&str>], stand: Arc<Stand>, with: With, start: Option<StartOne>) -> Run {
    let (out, err) = (Arc::new(Text::default()), Arc::new(Text::default()));
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    let signals = ProcessSignals::listen().unwrap();
    let null = std::fs::File::open("/dev/null").unwrap();
    let input = crate::input::Input::from_fd(std::os::fd::IntoRawFd::into_raw_fd(null));
    let mut host = Host::new(Arc::new(ksp_kinds::all()), io, input, signals.clone());
    host.screen = with.screen.map(|screen| screen as Arc<dyn ScreenHost>);
    host.extra_ca_files = with.ca_files;
    host.terminal = with.terminal;
    let plan = Plan {
        projects: projects.iter().map(|p| p.map(str::to_owned)).collect(),
        every_project: with.every,
        options: StartOptions {
            all: with.all,
            named: with.named,
            log_format: with.log_format,
            web: with.web,
            ..StartOptions::default()
        },
    };
    let hooks = Hooks {
        start: start.unwrap_or_else(|| start_of(&stand)),
        page: with.page.unwrap_or_else(|| Arc::new(|_| Box::pin(async { None }))),
        picker: with.ask.or_else(|| with.picker.map(|picker| picker as Arc<dyn Picker>)),
    };
    let env = w.env.clone();
    let done = tokio::spawn(async move { run_many(plan, env, host, hooks).await });
    Run {
        out,
        err,
        signals,
        stand,
        done,
    }
}

impl Run {
    async fn says(&self, stream: &Arc<Text>, part: &str) {
        within(async {
            while !stream.text().contains(part) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await;
    }
    async fn ended(self) -> (Result<i32, String>, String, String) {
        let code = within(self.done).await.unwrap();
        (code, self.out.text(), self.err.text())
    }
    fn reasons(&self) -> Vec<String> {
        let mut reasons = self.stand.reasons.lock().unwrap().clone();
        reasons.sort();
        reasons
    }
}

const HINT: &str = "Connect your agent (once): ksproxy mcp-template claude --all-projects";

fn two() -> World {
    world(&[(Some("shop"), ssh("web1")), (Some("ops"), ssh("web2"))])
}

#[tokio::test]
async fn every_line_carries_its_project_and_ctrl_c_stops_all_with_0() {
    let w = two();
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), all());
    got.says(&got.out, HINT).await;
    got.signals.send(Signal::Interrupt);
    let reasons = |r: &Run| r.reasons();
    within(async {
        while reasons(&got).len() < 2 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
    assert_eq!(got.reasons(), ["ops: signal", "shop: signal"]);
    let given: Vec<_> = got
        .stand
        .given
        .lock()
        .unwrap()
        .iter()
        .map(|g| (g.label.clone(), g.several, g.all, g.log_names.clone(), g.vault))
        .collect();
    assert_eq!(given.len(), 2);
    assert!(given.contains(&("[shop] ".into(), true, true, vec!["web1".into(), "web2".into()], true)));
    let (code, out, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    // The hint is said once, with no prefix; a line without its end is ended with its prefix.
    assert_eq!(out.matches(HINT).count(), 1);
    assert!(
        out.contains("[shop] closing\n") && out.contains("[ops] closing\n"),
        "{out}"
    );
    assert!(
        err.contains("[shop] opened shop\n") && err.contains("[ops] opened ops\n"),
        "{err}"
    );
}

#[tokio::test]
async fn a_session_that_ends_on_its_own_or_cannot_start_stops_the_others() {
    for (does, said) in [
        (Does::Ends, ""),
        (Does::Rejects, "[shop] ksproxy: it could not start\n"),
        (Does::Panics, ""),
    ] {
        let w = two();
        let stand: Arc<Stand> = Arc::default();
        stand.set("shop", does);
        let release = stand.hold("shop");
        let got = run(&w, &[Some("shop"), Some("ops")], stand, all());
        got.says(&got.err, "opened ops").await;
        release.notify_one();
        let stand = got.stand.clone();
        let (code, _, err) = got.ended().await;
        assert_eq!(code, Ok(1), "{does:?}");
        assert_eq!(
            *stand.reasons.lock().unwrap(),
            ["ops: another project stopped"],
            "{does:?}"
        );
        assert!(err.contains(said), "{err}");
    }
}

#[tokio::test]
async fn a_session_that_gives_1_is_a_failed_run() {
    let w = two();
    let stand: Arc<Stand> = Arc::default();
    stand.set("shop", Does::Fails);
    let got = run(&w, &[Some("shop"), Some("ops")], stand, all());
    got.says(&got.out, HINT).await;
    got.signals.send(Signal::Terminate);
    assert_eq!(got.ended().await.0, Ok(1));
}

#[tokio::test]
async fn each_pre_check_in_order_stops_before_anything_opens() {
    let refused = async |w: &World, projects: &[Option<&str>], with: With| {
        let got = run(w, projects, Arc::default(), with);
        let stand = got.stand.clone();
        let (code, out, err) = got.ended().await;
        assert!(stand.given.lock().unwrap().is_empty());
        (code, out, err)
    };
    // An inventory that does not load, then a session that runs.
    let w = world(&[(Some("shop"), ssh("web1")), (Some("ops"), "{".into())]);
    live(&w, Some("shop"));
    let (code, _, err) = refused(&w, &[Some("shop"), Some("ops")], all()).await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("is not valid JSON"), "{err}");
    let w = two();
    live(&w, Some("ops"));
    let (code, _, err) = refused(&w, &[Some("shop"), Some("ops")], all()).await;
    let running = format!(
        "[ops] a session is already running (pid {}); stop it with Ctrl-C in its terminal\n",
        std::process::id()
    );
    assert_eq!((code, err), (Ok(1), running));
    // Without --all and without a terminal.
    let w = two();
    let (code, _, err) = refused(&w, &[Some("shop"), Some("ops")], With::default()).await;
    assert_eq!(
        (code, err.as_str()),
        (Ok(1), "several projects need --all when not running in a terminal\n")
    );
    // A project name that breaks the rule rejects.
    let (code, _, _) = refused(&w, &[Some("Shop")], all()).await;
    assert_eq!(code, Err(paths::PROJECT_RULE.to_owned()));
    // An inventory that others can change.
    let w = two();
    let file = format!("{}/c/projects/ops.json", w.folder);
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o666)).unwrap();
    let (code, _, err) = refused(&w, &[Some("shop"), Some("ops")], all()).await;
    assert_eq!(code, Ok(1));
    assert!(
        err.starts_with("the inventory can be changed by other users, so it is not used:\n"),
        "{err}"
    );
}

fn every() -> With {
    With { every: true, ..all() }
}

#[tokio::test]
async fn all_projects_skips_a_running_one_and_leaves_out_one_with_nothing() {
    let w = world(&[
        (None, ssh("web0")),
        (Some("shop"), ssh("web1")),
        (Some("ops"), "not json".into()),
        (Some("zz"), json!({})),
    ]);
    live(&w, Some("ops"));
    let got = run(
        &w,
        &[None, Some("ops"), Some("shop"), Some("zz")],
        Arc::default(),
        every(),
    );
    got.says(&got.out, HINT).await;
    got.signals.send(Signal::HangUp);
    let stand = got.stand.clone();
    let (code, _, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    let skipped = format!(
        "[ops] already running (pid {}): skipped\n[zz] nothing to open: left out\n",
        std::process::id()
    );
    assert!(err.starts_with(&skipped), "{err}");
    let mut projects: Vec<_> = stand.given.lock().unwrap().iter().map(|g| g.project.clone()).collect();
    projects.sort();
    assert_eq!(projects, [None, Some("shop".to_owned())]);

    // Every project running; nothing to open anywhere; a wrong inventory of one that does not run.
    let w = two();
    live(&w, Some("shop"));
    live(&w, Some("ops"));
    let (code, _, err) = run(&w, &[Some("shop"), Some("ops")], Arc::default(), every())
        .ended()
        .await;
    assert_eq!(code, Ok(1));
    assert!(err.ends_with("every project is already running\n"), "{err}");
    let w = world(&[(Some("shop"), json!({}))]);
    let (code, _, err) = run(&w, &[Some("shop")], Arc::default(), every()).ended().await;
    assert_eq!(
        (code, err.as_str()),
        (
            Ok(1),
            "[shop] nothing to open: left out\nno project has anything to open\n"
        )
    );
    let w = world(&[(Some("shop"), ssh("web1")), (Some("ops"), "{".into())]);
    let (code, _, err) = run(&w, &[Some("ops"), Some("shop")], Arc::default(), every())
        .ended()
        .await;
    assert_eq!(code, Ok(1));
    assert!(err.starts_with("[ops] "), "{err}");
}

#[tokio::test]
async fn a_project_whose_only_target_does_not_open_is_left_out_and_its_count_line_comes_after() {
    let w = two();
    let stand: Arc<Stand> = Arc::default();
    stand.set("ops", Does::Empty);
    let release = stand.hold("ops");
    let got = run(&w, &[Some("shop"), Some("ops")], stand, every());
    got.says(&got.err, "opened shop").await;
    release.notify_one();
    got.says(&got.err, "\n2 targets: 1 up, 1 skipped\n\n").await;
    got.signals.send(Signal::Interrupt);
    let (code, out, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    let left = err.find("[ops] nothing to open: left out").expect("the left out line");
    let count = err.find("targets:").expect("the count line");
    assert!(left < count, "{err}");
    assert!(out.contains(HINT));
}

#[tokio::test]
async fn a_ctrl_c_while_the_part_of_a_left_out_project_is_held_ends_the_table_without_a_count() {
    let w = two();
    let stand: Arc<Stand> = Arc::default();
    stand.set("ops", Does::Empty);
    let release = stand.hold("ops");
    let got = run(&w, &[Some("shop"), Some("ops")], stand, every());
    got.says(&got.err, "opened shop").await;
    got.signals.send(Signal::Interrupt);
    release.notify_one();
    let (code, _, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    assert!(!err.contains("target:") && !err.contains("targets:"), "{err}");
}

#[tokio::test]
async fn nothing_opened_anywhere_is_1() {
    let w = two();
    let stand: Arc<Stand> = Arc::default();
    stand.set("shop", Does::Empty);
    stand.set("ops", Does::Empty);
    let (code, out, err) = run(&w, &[Some("shop"), Some("ops")], stand, every()).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.ends_with("no project has anything to open\n"), "{err}");
    assert!(!out.contains(HINT));
}

#[tokio::test]
async fn one_project_has_no_prefix_and_no_hint_of_every_project() {
    let w = two();
    let got = run(&w, &[Some("shop")], Arc::default(), all());
    got.says(&got.err, "opened shop").await;
    got.signals.send(Signal::Interrupt);
    let stand = got.stand.clone();
    let (code, out, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    let given = stand.given.lock().unwrap();
    assert_eq!((given[0].label.as_str(), given[0].several), ("", false));
    assert!(
        err.contains("\nopened shop\n") && !out.contains("Connect"),
        "{out}{err}"
    );
}

#[tokio::test]
async fn the_picker_runs_once_for_each_project_and_what_was_picked_goes_by_kind_key() {
    let w = two();
    let picks = Arc::new(Picks::default());
    picks.answers.lock().unwrap().extend([Some(vec![0]), Some(vec![])]);
    let with = With {
        picker: Some(picks.clone()),
        ..With::default()
    };
    // A list with a project where nothing was picked stops.
    let (code, _, err) = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with)
        .ended()
        .await;
    assert_eq!((code, err.as_str()), (Ok(1), "[ops] nothing selected\n"));
    assert_eq!(
        *picks.titles.lock().unwrap(),
        ["[shop] Which ssh targets?", "[ops] Which ssh targets?"]
    );
    // With --all-projects it is left out, and a cancelled picker stops all.
    picks.answers.lock().unwrap().extend([Some(vec![0]), Some(vec![])]);
    let with = With {
        every: true,
        picker: Some(picks.clone()),
        ..With::default()
    };
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
    got.says(&got.err, "opened shop").await;
    got.signals.send(Signal::Interrupt);
    let stand = got.stand.clone();
    let (code, _, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    assert!(err.starts_with("[ops] nothing to open: left out\n"), "{err}");
    {
        let given = stand.given.lock().unwrap();
        assert_eq!(given.len(), 1);
        assert_eq!(given[0].named.kinds["ssh"], ["web1"]);
        assert_eq!(given[0].named.kinds.len(), 17);
        assert_eq!(given[0].named.ports, Some(Vec::new()));
    }
    picks.answers.lock().unwrap().extend([None]);
    let with = With {
        every: true,
        picker: Some(picks.clone()),
        ..With::default()
    };
    let (code, _, err) = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with)
        .ended()
        .await;
    assert_eq!((code, err.as_str()), (Ok(1), "[shop] nothing selected\n"));
}

#[tokio::test]
async fn names_that_are_given_go_to_every_start_as_they_are() {
    let w = two();
    let with = With {
        named: Named {
            kinds: [("ssh".to_owned(), vec!["web1".to_owned()])].into(),
            ports: None,
        },
        ..With::default()
    };
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
    got.says(&got.out, HINT).await;
    got.signals.send(Signal::Interrupt);
    let stand = got.stand.clone();
    assert_eq!(got.ended().await.0, Ok(0));
    let given = stand.given.lock().unwrap();
    for one in given.iter() {
        assert_eq!(one.named.kinds.len(), 1);
        // The name that a project does not have gives no chosen name; its start says so.
        assert_eq!(one.log_names, ["web1"]);
    }
}

#[derive(Default)]
struct Screen {
    calls: Mutex<Vec<String>>,
    fails: bool,
    // The work of the open screen fails once this is told.
    broken: Arc<Notify>,
}

impl ScreenHost for Screen {
    fn failed(&self) -> Boxed<'static, String> {
        let broken = self.broken.clone();
        Box::pin(async move {
            broken.notified().await;
            "internal error".to_owned()
        })
    }
    fn targets(&self, _: &[crate::table::ChosenName]) {}
    fn register(&self, _: crate::screen_host::Registered) {}
    fn connect(&self, part: Connect) {
        let text = match part {
            Connect::Local(command) => command,
            Connect::Web(address) => address,
            Connect::WebEnded => "ended".into(),
        };
        self.calls.lock().unwrap().push(text);
    }
    fn open(&self) -> Result<(), String> {
        self.calls.lock().unwrap().push("open".into());
        match self.fails {
            true => Err("no terminal".into()),
            false => Ok(()),
        }
    }
    fn close(&self) {}
}

#[tokio::test]
async fn the_screen_opens_once_every_project_is_ready_and_one_that_cannot_stops_all() {
    for fails in [false, true] {
        let w = two();
        let screen = Arc::new(Screen {
            fails,
            ..Screen::default()
        });
        let with = With {
            screen: Some(screen.clone()),
            ..all()
        };
        let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
        if !fails {
            got.says(&got.out, HINT).await;
            got.signals.send(Signal::Interrupt);
        }
        let stand = got.stand.clone();
        let (code, _, _) = got.ended().await;
        assert_eq!(code, Ok(i32::from(fails)));
        let calls = screen.calls.lock().unwrap().clone();
        assert_eq!(calls, ["ksproxy mcp-template claude --all-projects", "open"]);
        if fails {
            let mut reasons = stand.reasons.lock().unwrap().clone();
            reasons.sort();
            assert_eq!(reasons, ["ops: error: no terminal", "shop: error: no terminal"]);
        }
    }
}

#[tokio::test]
async fn a_line_of_start_many_that_cannot_be_written_stops_every_session() {
    let w = two();
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), all());
    got.out.closed.store(true, Ordering::SeqCst);
    let stand = got.stand.clone();
    assert_eq!(got.ended().await.0, Ok(1));
    let mut reasons = stand.reasons.lock().unwrap().clone();
    reasons.sort();
    assert_eq!(reasons, ["ops: output closed", "shop: output closed"]);
}

#[tokio::test]
async fn a_start_that_is_dropped_ends_its_sessions() {
    let w = two();
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), all());
    got.says(&got.out, HINT).await;
    let stand = got.stand.clone();
    got.done.abort();
    within(async {
        // Each session holds the stand-in until its task is gone.
        while Arc::strong_count(&stand) > 2 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
}

// The signal is in every receiver before any session can act on it: a session that is over at once is not one that
// ended on its own, however late the task of the signals runs.
#[test]
fn a_signal_counts_as_a_stop_as_soon_as_it_is_sent() {
    let (signals, heard) = broadcast::channel(4);
    let running = Running {
        says: Says {
            out: Arc::new(Text::default()),
            err: Arc::new(Text::default()),
            several: true,
        },
        sessions: 1,
        heard: Mutex::new(heard),
        stopping: Arc::default(),
        table: None,
        stops: Vec::new(),
        halts: Vec::new(),
        progress: Mutex::default(),
        every_ready: watch::Sender::new(false),
        settled: watch::Sender::new(false),
    };
    assert!(!running.stopping());
    signals.send(Signal::Resize).unwrap();
    assert!(!running.stopping());
    signals.send(Signal::Interrupt).unwrap();
    running.ended_alone();
    assert!(running.stopping() && !lock(&running.progress).failed);
}

#[derive(Default)]
struct Page {
    lines: Arc<Mutex<Vec<String>>>,
    closed: Arc<AtomicBool>,
}

struct Open(Arc<Mutex<Vec<String>>>, Arc<AtomicBool>);

impl PageSend for Open {
    fn send(&self, line: &Value) {
        self.0.lock().unwrap().push(js::stringify(line));
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.1.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_one_page_hears_of_a_left_out_project_one_stop_and_the_remembered_names() {
    let w = two();
    let stand: Arc<Stand> = Arc::default();
    stand.set("ops", Does::Empty);
    let release = stand.hold("ops");
    let page = Page::default();
    let (lines, closed) = (page.lines.clone(), page.closed.clone());
    let shared: Arc<Mutex<Option<SharedPage>>> = Arc::default();
    let keep = shared.clone();
    let screen = Arc::new(Screen::default());
    let with = With {
        web: true,
        screen: Some(screen.clone()),
        page: Some(Arc::new(move |ask: PageAsk| {
            let open = Open(lines.clone(), closed.clone());
            Box::pin(async move {
                (ask.say)("the page is here");
                assert!(!(ask.stopped)());
                (ask.on_address)(Some("http://127.0.0.1:1/#k=ab"));
                (ask.on_address)(None);
                // A line that is no test is dropped.
                (ask.on_line)(&Object::new());
                Some(Arc::new(open) as Arc<dyn PageSend>)
            })
        })),
        ..every()
    };
    let start: StartOne = {
        let inner = start_of(&stand);
        Arc::new(move |options, env, host, session| {
            let web = session.as_ref().and_then(|s| s.web.clone()).expect("the page");
            *keep.lock().unwrap() = Some(web.clone());
            (web.send)(json!({"project": "x"}));
            inner(options, env, host, session)
        })
    };
    let got = run_as(&w, &[Some("shop"), Some("ops")], stand, with, Some(start));
    got.says(&got.err, "opened shop").await;
    release.notify_one();
    got.says(&got.out, HINT).await;
    let send = shared.lock().unwrap().clone().expect("the page").send;
    send(json!({"stopping": true}));
    send(json!({"stopping": true}));
    got.signals.send(Signal::Interrupt);
    let (code, _, err) = got.ended().await;
    assert_eq!(code, Ok(0));
    assert!(err.starts_with("the page is here\n"), "{err}");
    let lines = page.lines.lock().unwrap().clone();
    let count = |line: &str| lines.iter().filter(|one| *one == line).count();
    assert_eq!(count(r#"{"ended":"ops"}"#), 1, "{lines:?}");
    assert_eq!(count(r#"{"stopping":true}"#), 1, "{lines:?}");
    assert_eq!(count(r#"{"remembered":[]}"#), 1, "{lines:?}");
    assert_eq!(screen.calls.lock().unwrap()[..2], ["http://127.0.0.1:1/#k=ab", "ended"]);
    // The page is closed with the run, though a send of it is kept.
    assert!(page.closed.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_does_not_open_leaves_the_run_without_one() {
    let w = two();
    let with = With {
        web: true,
        page: Some(Arc::new(|_| Box::pin(async { None }))),
        ..all()
    };
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
    got.says(&got.out, HINT).await;
    got.signals.send(Signal::Interrupt);
    assert_eq!(got.ended().await.0, Ok(0));
}

#[tokio::test]
async fn a_named_file_that_others_can_change_and_a_ca_file_that_is_not_there_stop_before_anything_opens() {
    let refused = async |w: &World| {
        let got = run(w, &[Some("shop"), Some("ops")], Arc::default(), all());
        let stand = got.stand.clone();
        let (code, _, err) = got.ended().await;
        assert!(stand.given.lock().unwrap().is_empty());
        (code, err)
    };
    let mut keyed = ssh("web2");
    let w = two();
    let key = format!("{}/key", w.folder);
    // A certificate, so that nothing but who can change it refuses it.
    std::fs::write(&key, include_str!("../../commands/tests/cli/certs/shop.pem")).unwrap();
    std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o666)).unwrap();
    keyed["extraCaFiles"] = json!([key]);
    std::fs::write(format!("{}/c/projects/ops.json", w.folder), js::stringify(&keyed)).unwrap();
    let (code, err) = refused(&w).await;
    assert_eq!(code, Ok(1));
    assert!(
        err.contains("can be changed by other users") && err.contains(&key),
        "{err}"
    );
    // In a folder that only the owner writes: the access check passes, and the trust of the file fails.
    let w = two();
    let mut trusting = ssh("web2");
    trusting["extraCaFiles"] = json!([format!("{}/no-such-ca.pem", w.folder)]);
    std::fs::write(format!("{}/c/projects/ops.json", w.folder), js::stringify(&trusting)).unwrap();
    let (code, err) = refused(&w).await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("no-such-ca.pem"), "{err}");
}

// A picker that never answers; `asked` once it was called.
#[derive(Default)]
struct Silent {
    asked: AtomicBool,
}

impl Picker for Silent {
    fn pick<'a>(&'a self, _: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        self.asked.store(true, Ordering::SeqCst);
        Box::pin(std::future::pending())
    }
}

async fn until(what: impl Fn() -> bool) {
    within(async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
}

// As the process of Node, which has no handler yet: the signal ends it.
#[tokio::test]
async fn a_signal_before_any_session_ends_the_run_with_the_code_of_the_signal() {
    let w = two();
    let silent = Arc::new(Silent::default());
    let with = With {
        ask: Some(silent.clone()),
        ..With::default()
    };
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
    until(|| silent.asked.load(Ordering::SeqCst)).await;
    got.signals.send(Signal::Interrupt);
    let stand = got.stand.clone();
    let (code, ..) = got.ended().await;
    assert_eq!(code, Ok(130));
    assert!(stand.given.lock().unwrap().is_empty());
    for (signal, number) in [
        (Signal::Interrupt, 130),
        (Signal::Terminate, 143),
        (Signal::HangUp, 129),
    ] {
        let opening = Arc::new(AtomicBool::new(false));
        let opened = opening.clone();
        let with = With {
            web: true,
            page: Some(Arc::new(move |_| {
                opened.store(true, Ordering::SeqCst);
                Box::pin(std::future::pending())
            })),
            ..all()
        };
        let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
        until(|| opening.load(Ordering::SeqCst)).await;
        got.signals.send(signal);
        let stand = got.stand.clone();
        let (code, ..) = got.ended().await;
        assert_eq!(code, Ok(number));
        assert!(stand.given.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn every_session_gets_the_ca_files_and_a_signal_ends_the_question_of_the_shared_terminal() {
    let w = two();
    let file = format!("{}/ca.pem", w.folder);
    std::fs::write(&file, include_str!("../../commands/tests/cli/certs/shop.pem")).unwrap();
    let with = With {
        ca_files: vec![CaFile {
            written: file.clone(),
            path: file,
        }],
        ..all()
    };
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
    got.says(&got.out, HINT).await;
    let terminal = {
        let given = got.stand.given.lock().unwrap();
        assert_eq!(given.len(), 2);
        assert!(given.iter().all(|one| one.ca_files == 1 && one.trusted == 1));
        given[0].terminal.clone()
    };
    assert!(!terminal.stopped());
    got.signals.send(Signal::Interrupt);
    until(|| terminal.stopped()).await;
    assert_eq!(got.ended().await.0, Ok(0));
}

#[tokio::test]
async fn every_session_is_ready_only_once_the_last_one_is() {
    let stand = Arc::new(Stand::default());
    let release = stand.hold("ops");
    let w = two();
    let got = run(&w, &[Some("shop"), Some("ops")], stand, all());
    got.says(&got.err, "opened shop").await;
    let ready = got.stand.given.lock().unwrap()[0].every_ready.clone();
    assert!(!*ready.borrow(), "not while ops is still opening");
    release.notify_one();
    until(|| *ready.borrow()).await;
    got.signals.send(Signal::Interrupt);
    assert_eq!(got.ended().await.0, Ok(0));
}

// A keychain program of the store gets no credential variable of an inventory, also of a project that is not started.
#[tokio::test]
async fn the_store_is_made_without_the_variables_of_every_project() {
    let mut other = ssh("web3");
    other["redis"] =
        json!([{"name": "cache", "host": "db1.example.com", "passwordEnv": "OTHER_PW", "allow": ["GET *"]}]);
    let w = world(&[
        (Some("shop"), ssh("web1")),
        (Some("ops"), ssh("web2")),
        (Some("other"), other),
    ]);
    let (seen, program) = (format!("{}/seen", w.folder), format!("{}/keychain", w.folder));
    std::fs::write(&program, format!("#!/bin/sh\nenv >> '{seen}'\nexit 1\n")).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut w = w;
    for (name, value) in [
        ("KSPROXY_SECRET_TOOL", program.as_str()),
        ("KSPROXY_SECURITY", program.as_str()),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere/bus"),
        ("OTHER_PW", "not-for-a-program"),
        ("PLAIN_MARK", "passed-on"),
    ] {
        w.env.insert(name.into(), value.into());
    }
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), all());
    got.says(&got.out, HINT).await;
    let store = got.stand.given.lock().unwrap()[0].store.clone().expect("a store");
    // The program says no, so the store would ask a passphrase, which no terminal gives.
    let written = store.write("kind", "name", &json!("value")).await;
    assert!(written.is_err(), "{written:?}");
    let seen = std::fs::read_to_string(seen).expect("the program ran");
    assert!(seen.contains("PLAIN_MARK=passed-on"), "{seen}");
    assert!(!seen.contains("not-for-a-program"), "{seen}");
    got.signals.send(Signal::Interrupt);
    assert_eq!(got.ended().await.0, Ok(0));
}

#[tokio::test]
async fn a_screen_whose_own_work_fails_stops_every_project() {
    let w = two();
    let screen = Arc::new(Screen::default());
    let with = With {
        screen: Some(screen.clone()),
        ..all()
    };
    let got = run(&w, &[Some("shop"), Some("ops")], Arc::default(), with);
    got.says(&got.out, HINT).await;
    screen.broken.notify_one();
    let stand = got.stand.clone();
    let (code, ..) = got.ended().await;
    assert_eq!(code, Ok(1));
    let mut reasons = stand.reasons.lock().unwrap().clone();
    reasons.sort();
    assert_eq!(reasons, ["ops: error: internal error", "shop: error: internal error"]);
}

// The CLOSING row of a project, as words.
fn closing_row(text: &str, project: &str) -> Option<usize> {
    let mut at = 0;
    text.split_inclusive('\n').find_map(|line| {
        let begins = at;
        at += line.len();
        let words: Vec<&str> = js::split_space(line)
            .into_iter()
            .filter(|word| !word.is_empty())
            .collect();
        words
            .windows(2)
            .any(|two| two == [project, "CLOSING"])
            .then_some(begins)
    })
}

// An ssh that opens a shared connection once the file `go` is there, and keeps the host of each call.
const SLOW_SSH: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo "$*" >> "$dir/calls"
case "$*" in *web1*) case "$*" in *-M*) while [ -d "$dir" ] && [ ! -e "$dir/go" ]; do sleep 0.02; done ;; esac ;; esac
exit 1
"#;

/// A project that ends on its own stops the others as the handler of Node does, in one piece: they count as stopped
/// when its CLOSING row is written, also while the task that takes the stop to them has not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_others_are_stopped_when_the_closing_row_of_a_project_that_ends_on_its_own_is_written() {
    let tool = json!({"command": [{"name": "tool", "program": "/bin/echo", "allow": ["hello"]}]});
    let shop = json!({"ssh": [
        {"name": "web1", "host": "web1.example.com", "allow": ["uptime"]},
        {"name": "web2", "host": "web2.example.com", "allow": ["uptime"]},
    ]});
    let w = world(&[(Some("shop"), shop), (Some("jira"), tool)]);
    let ssh = format!("{}/ssh", w.folder);
    std::fs::write(&ssh, SLOW_SSH).unwrap();
    std::fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut w = w;
    w.env.insert("KSPROXY_SSH".into(), ssh);
    let session = paths::session_dir(&paths::with_project(&w.env, Some("jira"))).unwrap();

    let (go, hold) = watch::channel(false);
    let shop_stop: Arc<Mutex<Option<watch::Receiver<bool>>>> = Arc::default();
    let calls = format!("{}/calls", w.folder);
    let start: StartOne = {
        let (shop_stop, asked) = (shop_stop.clone(), calls.clone());
        Arc::new(move |options, env, mut host, given: Option<Session>| {
            if env.get("KSPROXY_PROJECT").is_some_and(|name| name == "shop") {
                *shop_stop.lock().unwrap() = given.as_ref().map(|given| given.halt.subscribe());
                host.hooks.hold_stop = Some(hold.clone());
            }
            let first = env.get("KSPROXY_PROJECT").is_some_and(|name| name == "jira");
            let asked = asked.clone();
            Box::pin(async move {
                // jira begins once shop is at the open of its first target.
                while first && !std::fs::read_to_string(&asked).is_ok_and(|calls| calls.contains("web1")) {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                crate::start::start_in(options, env, host, given).await
            })
        })
    };
    let got = run_as(&w, &[Some("shop"), Some("jira")], Arc::default(), all(), Some(start));
    // jira cannot write its session file once its target is up: a folder is in its place.
    let told_at_the_row: Arc<Mutex<Option<bool>>> = Arc::default();
    let (seen, stop) = (told_at_the_row.clone(), shop_stop.clone());
    let calls = format!("{}/calls", w.folder);
    *got.err.on_write.lock().unwrap() = Some(Box::new(move |text: &str| {
        if text.contains("UP") && text.contains("jira/tool") {
            std::fs::create_dir_all(format!("{session}/session.json")).unwrap();
        }
        if closing_row(text, "jira").is_some() {
            let stop = stop.lock().unwrap();
            *seen.lock().unwrap() = stop.as_ref().map(|stop| *stop.borrow());
        }
    }));
    within(async {
        while closing_row(&got.err.text(), "jira").is_none() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
    assert_eq!(*told_at_the_row.lock().unwrap(), Some(true), "told before the row");
    // The open of shop ends while its stop task is held back: nothing more of shop is opened.
    std::fs::write(format!("{}/go", w.folder), "").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let text = got.err.text();
    // The open of web1 failed by itself, which is said as ever; web2 is not begun.
    assert!(!text.contains("shop/web2"), "{text}");
    go.send_replace(true);
    let (code, _, err) = got.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let shop = closing_row(&err, "shop").expect("shop closed");
    assert!(err[shop..].contains("another project stopped"), "{err}");
    assert!(!std::fs::read_to_string(calls).unwrap().contains("web2"), "{err}");
    assert!(closing_row(&err, "jira").expect("jira closed") < shop, "{err}");
}

// Every stop that start_many sends itself (a closed stream, a screen that fails, a project that ends on its own) is at
// each session before its task has heard of it.
#[test]
fn a_stop_of_start_many_is_at_every_session_at_once() {
    let (_signals, heard) = broadcast::channel(4);
    let halts = [watch::Sender::new(false), watch::Sender::new(false)];
    let asked = [watch::Sender::new(None), watch::Sender::new(None)];
    let running = Running {
        says: Says {
            out: Arc::new(Text::default()),
            err: Arc::new(Text::default()),
            several: true,
        },
        sessions: 2,
        heard: Mutex::new(heard),
        stopping: Arc::default(),
        table: None,
        stops: asked.to_vec(),
        halts: halts.to_vec(),
        progress: Mutex::default(),
        every_ready: watch::Sender::new(false),
        settled: watch::Sender::new(false),
    };
    let own = halts[0].subscribe();
    running.halt(Some(0));
    assert!(!*own.borrow() && *halts[1].borrow(), "but the one that ends");
    // Nobody is woken: each session does that for itself.
    assert!(!halts[1].subscribe().has_changed().unwrap());
    running.stop_all(OUTPUT_CLOSED);
    assert!(*halts[0].borrow() && *halts[1].borrow());
    assert!(asked.iter().all(|one| one.borrow().as_deref() == Some(OUTPUT_CLOSED)));
}

// The question that the shared terminal ends at a signal frees an open: every session has its stop value by then, as
// each session of Node has fired its signals before its terminal is stopped.
#[tokio::test]
async fn a_signal_is_at_every_session_before_the_shared_terminal_ends_its_question() {
    let stand = Arc::new(Stand::default());
    let halts: Arc<Mutex<Vec<watch::Receiver<bool>>>> = Arc::default();
    let start: StartOne = {
        let (halts, inner) = (halts.clone(), start_of(&stand));
        Arc::new(move |options, env, host, given: Option<Session>| {
            let halt = given.as_ref().map(|given| given.halt.subscribe());
            halts.lock().unwrap().extend(halt);
            inner(options, env, host, given)
        })
    };
    let w = two();
    let got = run_as(&w, &[Some("shop"), Some("ops")], stand, all(), Some(start));
    got.says(&got.out, HINT).await;
    let terminal = got.stand.given.lock().unwrap()[0].terminal.clone();
    got.signals.send(Signal::Interrupt);
    until(|| terminal.stopped()).await;
    // The stand-in never sets it itself.
    assert!(halts.lock().unwrap().iter().all(|halt| *halt.borrow()));
    assert_eq!(got.ended().await.0, Ok(0));
}

// A session that said it ends on its own has stopped the others already: they get the reason, also when it has nothing
// open a moment later, which alone would leave it out and stop nobody.
#[tokio::test]
async fn others_that_were_stopped_get_the_reason_also_from_a_project_that_is_left_out_after_all() {
    let stand = Arc::new(Stand::default());
    let start: StartOne = {
        let inner = start_of(&stand);
        Arc::new(move |options, env, host, given: Option<Session>| {
            if env.get("KSPROXY_PROJECT").is_some_and(|name| name == "ops") {
                return Box::pin(async move {
                    let given = given.expect("a session");
                    assert!((given.ending)(true));
                    (given.ended)(false);
                    Ok(1)
                });
            }
            inner(options, env, host, given)
        })
    };
    let w = two();
    let got = run_as(&w, &[Some("shop"), Some("ops")], stand, every(), Some(start));
    let reasons = got.stand.clone();
    within(async {
        while reasons.reasons.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
    assert_eq!(got.reasons(), ["shop: another project stopped"]);
    assert_eq!(got.ended().await.0, Ok(1));
}

// A session that was stopped and never gets the reason, as from one that hangs before it sends it, ends all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_session_does_not_wait_for_ever_for_the_reason() {
    let shop = json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]});
    let mut w = world(&[(Some("shop"), shop)]);
    let ssh = format!("{}/ssh", w.folder);
    std::fs::write(&ssh, SLOW_SSH).unwrap();
    std::fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    w.env.insert("KSPROXY_SSH".into(), ssh);
    let halts: Arc<Mutex<Option<watch::Sender<bool>>>> = Arc::default();
    let never = watch::Sender::new(None);
    let start: StartOne = {
        let (halts, never) = (halts.clone(), never.clone());
        Arc::new(move |options, env, host, mut given: Option<Session>| {
            if let Some(given) = &mut given {
                given.stop = never.subscribe();
                *halts.lock().unwrap() = Some(given.halt.clone());
            }
            Box::pin(crate::start::start_in(options, env, host, given))
        })
    };
    let got = run_as(&w, &[Some("shop")], Arc::default(), all(), Some(start));
    let calls = format!("{}/calls", w.folder);
    until(|| std::fs::read_to_string(&calls).is_ok_and(|calls| calls.contains("web1"))).await;
    let halt = halts.lock().unwrap().clone().expect("a session");
    halt.send_if_modified(|halted| {
        *halted = true;
        false
    });
    std::fs::write(format!("{}/go", w.folder), "").unwrap();
    let (_, _, err) = got.ended().await;
    let shop = closing_row(&err, "session").expect("closed");
    assert!(err[shop..].contains("another project stopped"), "{err}");
}

// A signal right after the last look of start_many for one, before the first step of any session: each of them ends at
// it. The stand-in only sends it as the start of the first project is called.
#[tokio::test]
async fn a_signal_before_the_first_step_of_the_sessions_reaches_every_one_of_them() {
    let tool = || json!({"command": [{"name": "tool", "program": "/bin/echo", "allow": ["hello"]}]});
    let w = world(&[(Some("shop"), tool()), (Some("ops"), tool()), (Some("jira"), tool())]);
    let signals: Arc<std::sync::OnceLock<ProcessSignals>> = Arc::default();
    let start: StartOne = {
        let (signals, sent) = (signals.clone(), AtomicBool::new(false));
        Arc::new(move |options, env, host, given| {
            if !sent.swap(true, Ordering::SeqCst) {
                signals.get().expect("the signals").send(Signal::Interrupt);
            }
            Box::pin(crate::start::start_in(options, env, host, given))
        })
    };
    let projects = [Some("shop"), Some("ops"), Some("jira")];
    let got = run_as(&w, &projects, Arc::default(), all(), Some(start));
    // The run begins only at the next await of this test.
    assert!(signals.set(got.signals.clone()).is_ok());
    let (code, _, err) = got.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    for project in ["shop", "ops", "jira"] {
        let closing = closing_row(&err, project).unwrap_or_else(|| panic!("{project}: {err}"));
        let row = err[closing..].lines().next().expect("a line");
        assert!(row.ends_with("Ctrl-C"), "{project}: {err}");
    }
}

// A signal that comes while the sessions are polled, here from within the poll of the first: the second, polled right
// after it, has not heard it yet, so that the first is still the first to act on it, as in the one handler of Node.
#[tokio::test]
async fn a_signal_that_comes_between_two_sessions_is_first_of_neither() {
    let sent = Arc::new(AtomicBool::new(false));
    let early = Arc::new(AtomicBool::new(false));
    let start: StartOne = {
        let (sent, early) = (sent.clone(), early.clone());
        Arc::new(move |_, env: Env, host: Host, given: Option<Session>| {
            let (sent, early) = (sent.clone(), early.clone());
            let first = env.get("KSPROXY_PROJECT").is_some_and(|name| name == "shop");
            Box::pin(async move {
                let mut given = given.expect("a session");
                let [mut heard, _] = given.signals.take().expect("the signals");
                if first {
                    host.signals.send(Signal::Interrupt);
                    sent.store(true, Ordering::SeqCst);
                } else {
                    assert!(sent.load(Ordering::SeqCst), "polled after the first");
                    early.store(heard.try_recv().is_ok(), Ordering::SeqCst);
                }
                // Taken already where it was heard too early.
                if !early.load(Ordering::SeqCst) {
                    assert_eq!(heard.recv().await.ok(), Some(Signal::Interrupt));
                }
                Ok(0)
            })
        })
    };
    let w = two();
    let got = run_as(&w, &[Some("shop"), Some("ops")], Arc::default(), all(), Some(start));
    let (code, ..) = got.ended().await;
    assert!(!early.load(Ordering::SeqCst), "heard before the relay");
    assert_eq!(code, Ok(0));
}

// Whether the text that says it has come.
struct Heard(Arc<dyn Stream>, &'static str, Arc<AtomicBool>);

impl Stream for Heard {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if text.contains(self.1) {
            self.2.store(true, Ordering::SeqCst);
        }
        self.0.write(text)
    }
    fn is_tty(&self) -> bool {
        self.0.is_tty()
    }
    fn columns(&self) -> Option<u64> {
        self.0.columns()
    }
    fn rows(&self) -> Option<u64> {
        self.0.rows()
    }
    fn device(&self) -> Option<u64> {
        self.0.device()
    }
}

// As Node, whose clean-up of a start with nothing open waits for no program, socket or timer: from the line that says so
// on, the session goes to its end in one poll, so that no other session comes between it and the line that leaves it out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_that_opened_nothing_ends_without_a_wait() {
    let shop = json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]});
    let ops = json!({"ssh": [{"name": "web2", "host": "web2.example.com", "allow": ["uptime"]}]});
    let mut w = world(&[(Some("shop"), shop), (Some("ops"), ops)]);
    let ssh = format!("{}/ssh", w.folder);
    ksp_base::started::spawn_alone(|| {
        std::fs::write(&ssh, include_str!("../../ssh/tests/common/fake-ssh.sh")).unwrap();
        std::fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    });
    w.env.insert("KSPROXY_SSH".into(), ssh);
    w.env.insert("KSPROXY_FAKE_FAIL".into(), "web2.example.com".into());
    let waits = Arc::new(AtomicUsize::new(0));
    let start: StartOne = {
        let waits = waits.clone();
        Arc::new(move |options, env, mut host: Host, given: Option<Session>| {
            let said = Arc::new(AtomicBool::new(false));
            host.io.stderr = Arc::new(Heard(host.io.stderr.clone(), "nothing could be opened", said.clone()));
            let waits = waits.clone();
            let mut run = Box::pin(crate::start::start_in(options, env, host, given));
            Box::pin(std::future::poll_fn(move |context| {
                let polled = run.as_mut().poll(context);
                if polled.is_pending() && said.load(Ordering::SeqCst) {
                    waits.fetch_add(1, Ordering::SeqCst);
                }
                polled
            }))
        })
    };
    let got = run_as(&w, &[Some("shop"), Some("ops")], Arc::default(), every(), Some(start));
    got.says(&got.err, "[ops] nothing to open: left out").await;
    got.signals.send(Signal::Interrupt);
    assert_eq!(got.ended().await.0, Ok(0));
    assert_eq!(waits.load(Ordering::SeqCst), 0);
}

// The code of a session that is over while another one still opens counts.
#[tokio::test]
async fn the_code_of_a_session_that_ends_before_all_are_ready_counts() {
    let stand = Arc::new(Stand::default());
    let release = stand.hold("ops");
    stand.does.lock().unwrap().insert("shop".into(), Does::Fails);
    let w = two();
    let got = run(&w, &[Some("shop"), Some("ops")], stand, all());
    got.says(&got.err, "opened shop").await;
    got.signals.send(Signal::Interrupt);
    within(async {
        while got.stand.reasons.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
    release.notify_one();
    assert_eq!(got.ended().await.0, Ok(1));
}

// A terminal that looks, as it is stopped, whether the session has the signal by then.
#[derive(Default)]
struct Looking {
    inner: StandInTerminal,
    session: Mutex<Option<broadcast::Receiver<Signal>>>,
    had_it: Mutex<Option<bool>>,
}

impl Exclusive for Looking {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.inner.run(work)
    }
}

impl OwnerTerminal for Looking {
    fn can_ask(&self) -> bool {
        self.inner.can_ask()
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        self.inner.exclusive(hidden)
    }
    fn note(&self, text: &str) {
        self.inner.note(text);
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        self.inner.ctrl_c_cancels(stop, before_block, work)
    }
    fn stop(&self) {
        if let Some(heard) = self.session.lock().unwrap().as_mut() {
            self.had_it.lock().unwrap().get_or_insert(heard.try_recv().is_ok());
        }
        self.inner.stop();
    }
    fn stopped(&self) -> bool {
        self.inner.stopped()
    }
}

// As the handler of Node: every session has the signal before the question of the shared terminal ends.
#[tokio::test]
async fn a_signal_is_handed_to_the_sessions_before_the_terminal_stops() {
    let terminal = Arc::new(Looking::default());
    let start: StartOne = {
        let terminal = terminal.clone();
        Arc::new(move |_, _, host: Host, given: Option<Session>| {
            let terminal = terminal.clone();
            Box::pin(async move {
                let mut given = given.expect("a session");
                let [heard, _] = given.signals.take().expect("the signals");
                terminal.session.lock().unwrap().get_or_insert(heard);
                host.signals.send(Signal::Interrupt);
                Ok(0)
            })
        })
    };
    let w = two();
    let with = With {
        terminal: Some(terminal.clone()),
        ..all()
    };
    let got = run_as(&w, &[Some("shop")], Arc::default(), with, Some(start));
    got.ended().await.0.ok();
    assert_eq!(*terminal.had_it.lock().unwrap(), Some(true));
}

// A signal that has come when the sessions are polled again is heard by the relay first: each of them finds every session
// stopped, as after the one handler of Node.
#[tokio::test]
async fn the_relay_hears_a_signal_before_the_sessions_go_on() {
    let halted: Arc<Mutex<Option<bool>>> = Arc::default();
    let looking = Arc::new(AtomicBool::new(false));
    let start: StartOne = {
        let (halted, looking) = (halted.clone(), looking.clone());
        Arc::new(move |_, _, host: Host, given: Option<Session>| {
            let (halted, looking) = (halted.clone(), looking.clone());
            let mut raw = host.signals.subscribe();
            Box::pin(async move {
                let mut given = given.expect("a session");
                let halt = given.halt.subscribe();
                let [mut heard, _] = given.signals.take().expect("the signals");
                looking.store(true, Ordering::SeqCst);
                // Woken by the signal itself, not by what the relay hands on.
                raw.recv().await.ok();
                halted.lock().unwrap().get_or_insert(*halt.borrow());
                heard.recv().await.ok();
                Ok(0)
            })
        })
    };
    let w = two();
    let got = run_as(&w, &[Some("shop")], Arc::default(), all(), Some(start));
    until(|| looking.load(Ordering::SeqCst)).await;
    got.signals.send(Signal::Interrupt);
    got.ended().await.0.ok();
    assert_eq!(*halted.lock().unwrap(), Some(true));
}

// A stop that is there when a session is polled is heard before its run takes a step: here before the header of the
// table, which a stop ends.
#[tokio::test]
async fn a_stop_is_heard_before_the_run_takes_a_step() {
    let mut w = world(&[(Some("shop"), ssh("web1"))]);
    let program = format!("{}/ssh", w.folder);
    ksp_base::started::spawn_alone(|| {
        std::fs::write(&program, include_str!("../../ssh/tests/common/fake-ssh.sh")).unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    });
    w.env.insert("KSPROXY_SSH".into(), program);
    let stopped = watch::Sender::new(Some(ANOTHER_STOPPED.to_owned()));
    let start: StartOne = {
        let stopped = stopped.clone();
        Arc::new(move |options, env, host, mut given: Option<Session>| {
            if let Some(given) = &mut given {
                given.stop = stopped.subscribe();
            }
            Box::pin(crate::start::start_in(options, env, host, given))
        })
    };
    let got = run_as(&w, &[Some("shop")], Arc::default(), all(), Some(start));
    let (_, _, err) = got.ended().await;
    assert!(!err.contains("KIND"), "{err}");
}
