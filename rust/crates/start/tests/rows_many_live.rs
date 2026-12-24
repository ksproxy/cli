//! test/kind-live-projects.test.js and test/start-many-order.test.js, through start itself, with the test-only live kind.
//! Its doctor cases are of the command doctor.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/live_kind.rs"]
mod live_kind;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::sync::Arc;

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::traits::{Boxed, Kinds};
use ksp_base::{Env, js};
use ksp_inventory::select::Item;
use ksp_start::screen_host::{Connect, Registered, ScreenHost};
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use ksp_start::table::ChosenName;
use ksp_start::targets::Picker;
use live_kind::{Control, kind_of, lock};
use serde_json::{Value, json};
use session::World;
use term::{Shape, Term, env_of, launch_many, plain, project};

const TOKEN_VAR: &str = "LIVE_TEST_TOKEN";

struct Made {
    control: Arc<Control>,
    gate: tokio::sync::watch::Sender<bool>,
    kinds: Arc<Kinds>,
}

// live, twin and late as live, and gfl whose open fails once the gate is open.
fn made() -> Made {
    let control = Arc::new(Control::default());
    let gate = tokio::sync::watch::Sender::new(false);
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(kind_of!("live", control.clone())));
    kinds.0.push(Arc::new(kind_of!("twin", control.clone())));
    let mut gfl = kind_of!("gfl", control.clone());
    gfl.fails_once = Some(gate.subscribe());
    kinds.0.push(Arc::new(gfl));
    let mut late = kind_of!("late", control.clone());
    late.waits_for_a_hold = true;
    kinds.0.push(Arc::new(late));
    Made {
        control,
        gate,
        kinds: Arc::new(kinds),
    }
}

fn environment(world: &World) -> Env {
    env_of(
        world,
        &[
            (TOKEN_VAR, "Qlive-S3CR3T-said-line-value"),
            ("KSPROXY_HEALTH_MS", "200"),
        ],
    )
}

fn live(who: &str, name: &str) -> Value {
    json!({"name": name, "description": format!("{who} live"), "allow": ["ping"]})
}

fn run(made: &Made, env: &Env, names: &[Option<&str>], every: bool, shape: Shape) -> Term {
    let kinds = made.kinds.clone();
    let all = StartOptions {
        all: true,
        verbose: true,
        ..StartOptions::default()
    };
    launch_many(env, names, every, all, shape, move |host: &mut Host, _| {
        host.kinds = kinds
    })
}

async fn all_ready(term: &Term, names: &[&str]) {
    for name in names {
        term.shows(&format!("[{name}] Leave this running")).await;
    }
}

fn session_targets(world: &World, name: &str) -> Vec<String> {
    let file = world.state(&format!("p/{name}/session/session.json"));
    let session = js::parse(&std::fs::read_to_string(file).expect("the session")).expect("JSON");
    session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| ["kind", "name"].map(|key| js::to_text(&t[key])).join(":"))
        .collect()
}

fn files_under(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the folder") {
        let entry = entry.expect("an entry");
        let kind = entry.file_type().expect("its type");
        if kind.is_dir() {
            files_under(&entry.path(), found);
        } else if kind.is_file() {
            found.push(entry.path());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_call_probe_and_down_line_of_two_projects_reaches_its_own_live_object() {
    let made = made();
    let world = World::new(&json!({}));
    for who in ["shop", "ops"] {
        project(&world, who, &json!({"live": [live(who, "l1")]}));
    }
    let env = environment(&world);
    let run = run(&made, &env, &[Some("shop"), Some("ops")], false, plain());
    all_ready(&run, &["shop", "ops"]).await;
    let opened = lock(&made.control.opened).clone();
    let of = |who: &str| {
        opened
            .iter()
            .find(|o| o.0 == format!("{who} live"))
            .expect("opened")
            .clone()
    };
    assert_eq!(opened.len(), 2);
    assert_ne!(of("shop").1, of("ops").1);

    for who in ["shop", "ops"] {
        let mut call_env = env.clone();
        call_env.insert("KSPROXY_PROJECT".into(), who.into());
        let stderr = |_: &str| {};
        let context = CallContext::new(
            &made.kinds,
            &ksp_wire::broker::Link,
            &call_env,
            &stderr,
            &ksp_wire::listen_status::key_file,
        );
        let answer = call_tool("live_call", &json!({"target": "l1", "command": "ping"}), &context).await;
        assert!(!answer.is_error, "{}", answer.text);
        assert_eq!(
            answer.text,
            format!("exit code: 0\n--- stdout ---\nl1 reached {}", of(who).1)
        );
        assert_eq!(session_targets(&world, who), ["live:l1"]);
    }
    run.until("a probe of each", |_| {
        let probes = lock(&made.control.probes);
        ["shop live", "ops live"]
            .iter()
            .all(|d| probes.iter().any(|p| p.0 == *d))
    })
    .await;
    for (description, nonce) in lock(&made.control.probes).iter() {
        let who = description.split(' ').next().expect("a project");
        assert_eq!(*nonce, of(who).1, "{description}");
    }
    // The live object stays in the memory of start: no file, no log and no terminal line holds it.
    run.shows("ops/l1").await;
    let nonces = [of("shop").1, of("ops").1];
    let mut files = Vec::new();
    files_under(std::path::Path::new(&world.folder.at("s")), &mut files);
    for file in files {
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap_or_default()).into_owned();
        assert!(nonces.iter().all(|nonce| !text.contains(nonce)), "{file:?}");
    }
    assert!(
        nonces
            .iter()
            .all(|nonce| !format!("{}{}", run.out.text(), run.err.text()).contains(nonce))
    );

    *lock(&made.control.down) = true;
    for who in ["shop", "ops"] {
        let end = format!("live object {} is down", of(who).2);
        let name = format!("{who}/l1");
        run.until("the DOWN line", |term| {
            term.err
                .text()
                .lines()
                .any(|l| l.contains(&name) && l.contains(" DOWN ") && l.ends_with(&end))
        })
        .await;
    }
    assert_eq!(run.stop().await.0, Ok(0));
}

// The picker that gives these answers and notes what it was asked.
#[derive(Default)]
struct Scripted {
    answers: std::sync::Mutex<std::collections::VecDeque<Vec<usize>>>,
    asked: std::sync::Mutex<Vec<(String, Vec<String>)>>,
}

impl Picker for Scripted {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        lock(&self.asked).push((title.into(), items.iter().map(|item| item.label.clone()).collect()));
        let answer = lock(&self.answers).pop_front();
        Box::pin(async move { Ok(answer) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_of_several_projects_offers_the_kinds_without_a_flag_and_opens_by_kind_key() {
    let made = made();
    let world = World::new(&json!({}));
    project(
        &world,
        "shop",
        &json!({"ssh": [{"name": "web1", "host": "web1.shop.example", "allow": ["uptime"]}],
            "live": [live("shop", "l1")], "twin": [live("shop", "t1")]}),
    );
    project(&world, "ops", &json!({"live": [live("ops", "l1"), live("ops", "l2")]}));
    let picker = Arc::new(Scripted::default());
    *lock(&picker.answers) = [vec![1, 2], vec![0], vec![0], vec![1]].into();
    let env = environment(&world);
    let (kinds, given) = (made.kinds.clone(), picker.clone());
    let projects = [Some("shop"), Some("ops")];
    let run = launch_many(
        &env,
        &projects,
        false,
        StartOptions::default(),
        plain(),
        move |host, _| {
            host.kinds = kinds;
            host.hooks.picker = Some(given);
        },
    );
    all_ready(&run, &["shop", "ops"]).await;
    let wanted: [(&str, &[&str]); 4] = [
        ("[shop] Which kinds of proxy?", &["ssh", "live", "twin"]),
        ("[shop] Which live targets?", &["l1"]),
        ("[shop] Which twin targets?", &["t1"]),
        ("[ops] Which live targets?", &["l1", "l2"]),
    ];
    let asked = lock(&picker.asked).clone();
    assert_eq!(asked.len(), 4, "{asked:?}");
    for ((title, labels), (wanted_title, wanted_labels)) in asked.iter().zip(wanted) {
        assert_eq!(title, wanted_title);
        assert_eq!(labels, wanted_labels);
    }
    assert_eq!(session_targets(&world, "shop"), ["live:l1", "twin:t1"]);
    assert_eq!(session_targets(&world, "ops"), ["live:l2"]);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn another_project_that_stops_ends_an_open_that_waits_to_be_stopped() {
    let made = made();
    let world = World::new(&json!({}));
    let mut held = live("shop", "h1");
    held["hold"] = true.into();
    let mut gives_up = live("ops", "g1");
    gives_up["after"] = "h1".into();
    project(&world, "shop", &json!({"live": [held]}));
    project(&world, "ops", &json!({"live": [gives_up]}));
    let env = environment(&world);
    let (code, _, err) = run(&made, &env, &[Some("shop"), Some("ops")], false, plain())
        .ended()
        .await;
    assert_eq!(code, Ok(1));
    assert_eq!(*lock(&made.control.holding), ["h1"]);
    assert_eq!(*lock(&made.control.gave_up), ["g1"]);
    assert_eq!(*lock(&made.control.aborted), ["h1"]);
    assert!(err.lines().any(|l| l == "[ops] nothing could be opened"), "{err}");
    assert!(
        err.lines()
            .any(|l| l.contains("shop/h1") && l.contains("SKIPPED") && l.ends_with(" stopped")),
        "{err}"
    );
    let closing = |l: &str| l.contains("--    shop") && l.ends_with("another project stopped");
    assert!(err.lines().any(closing), "{err}");
}

// The default inventory has no target; shop opens, ops fails once the gate is open.
fn ordered(made: &Made) -> (World, Term) {
    let world = World::new(&json!({}));
    project(&world, "shop", &json!({"live": [live("shop", "l1")]}));
    project(&world, "ops", &json!({"gfl": [{"name": "g1", "allow": ["ping"]}]}));
    let env = environment(&world);
    let projects = [None, Some("ops"), Some("shop")];
    let term = run(made, &env, &projects, true, plain());
    (world, term)
}

const LEFT_OPS: &str = "[ops] nothing to open: left out";

async fn shop_up(term: &Term) {
    term.until("the UP row of shop", |term| {
        term.err
            .text()
            .lines()
            .any(|l| l.starts_with("live  UP ") && l.contains("shop/l1"))
    })
    .await;
    // Its part of the table is done: the table waits for ops.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_count_line_comes_after_the_left_out_line_of_a_project_that_fails_last() {
    let made = made();
    let (_world, run) = ordered(&made);
    shop_up(&run).await;
    made.gate.send_replace(true);
    run.until("both", |term| {
        let err = term.err.text();
        err.contains(" targets: ") && err.contains(LEFT_OPS)
    })
    .await;
    let err = run.err.text();
    let block = format!("[ops] nothing could be opened\n{LEFT_OPS}\n\n2 targets: 1 up, 1 skipped\n\n");
    assert!(err.contains(&block), "{err}");
    assert!(
        err.find("[default] nothing to open: left out") < err.find(" targets: "),
        "{err}"
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

// Ctrl-C as ops says this line.
async fn stopped_at(line: &'static str) -> (Result<i32, String>, String) {
    let made = made();
    let (_world, run) = ordered(&made);
    shop_up(&run).await;
    let signals = run.signals.clone();
    let sent = std::sync::atomic::AtomicBool::new(false);
    run.err.on_write(Box::new(move |text, _| {
        if text.contains(line) && !sent.swap(true, std::sync::atomic::Ordering::SeqCst) {
            signals.send(Signal::Interrupt);
        }
        Ok(())
    }));
    made.gate.send_replace(true);
    let (code, _, err) = run.ended().await;
    (code, err)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ctrl_c_after_the_left_out_line_ends_the_table_without_a_count_line() {
    let (code, err) = stopped_at(LEFT_OPS).await;
    assert_eq!(code, Ok(0));
    assert!(
        err.contains(&format!("[ops] nothing could be opened\n{LEFT_OPS}\n")),
        "{err}"
    );
    assert!(!err.contains(" targets: "), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ctrl_c_before_the_project_that_opened_nothing_ends_leaves_it_in() {
    let (code, err) = stopped_at("[ops] nothing could be opened").await;
    // ops is not left out: its "nothing could be opened" fails the run.
    assert_eq!(code, Ok(1), "{err}");
    assert!(!err.contains(" targets: "), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_ends_on_its_own_tells_the_others_before_its_clean_up_closes_anything() {
    let made = made();
    let world = World::new(&json!({}));
    let mut held = live("shop", "h1");
    held["hold"] = true.into();
    project(&world, "shop", &json!({"live": [held]}));
    project(&world, "ops", &json!({"late": [live("ops", "g1")]}));
    let env = environment(&world);
    let run = run(&made, &env, &[Some("shop"), Some("ops")], false, plain());
    // ops ends on its own: once g1 is up, its session folder cannot be written. A folder where a file goes does it,
    // also for root.
    let blocked = world.state("p/ops/session/mcp.json/x");
    run.err.on_write(Box::new(move |text, _| {
        if text.lines().any(|l| l.starts_with("late  UP ") && l.contains("ops/g1")) {
            std::fs::create_dir_all(&blocked).expect("the folder");
        }
        Ok(())
    }));
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1));
    let log = |name: &str, end: &str| {
        let name = format!("--    {name} ");
        err.lines()
            .any(|l| l.contains(&name) && l.contains("CLOSING ") && l.contains(end))
    };
    assert!(log("ops", " error: "), "{err}");
    assert!(log("shop", "another project stopped"), "{err}");
    // The run failed: no summary of the table, though shop and g1 were up.
    assert!(!err.contains(" targets: ") && !err.contains(" target: "), "{err}");
    assert_eq!(*lock(&made.control.heard), [true]);
}

// A screen that takes its time to give the terminal back: the handler of a signal is then still at work while the
// project that the signal came in goes on to its end.
struct Slow;

impl ScreenHost for Slow {
    fn targets(&self, _: &[ChosenName]) {}
    fn register(&self, _: Registered) {}
    fn connect(&self, _: Connect) {}
    fn open(&self) -> Result<(), String> {
        Ok(())
    }
    fn close(&self) {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_stop_closes_the_table_before_the_project_that_it_came_in_can_end_it() {
    let made = made();
    let world = World::new(&json!({}));
    project(&world, "shop", &json!({"live": [live("shop", "l1")]}));
    project(&world, "ops", &json!({"gfl": [{"name": "g1", "allow": ["ping"]}]}));
    let env = environment(&world);
    let kinds = made.kinds.clone();
    let all = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let projects = [None, Some("ops"), Some("shop")];
    let run = launch_many(&env, &projects, true, all, plain(), move |host: &mut Host, _| {
        host.kinds = kinds;
        host.screen = Some(Arc::new(Slow));
    });
    shop_up(&run).await;
    let signals = run.signals.clone();
    let sent = std::sync::atomic::AtomicBool::new(false);
    run.err.on_write(Box::new(move |text, _| {
        if text.contains("[ops] nothing could be opened") && !sent.swap(true, std::sync::atomic::Ordering::SeqCst) {
            signals.send(Signal::Interrupt);
            // The handlers of the signal begin while the line is still being written.
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Ok(())
    }));
    made.gate.send_replace(true);
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(!err.contains(" targets: "), "{err}");
}
