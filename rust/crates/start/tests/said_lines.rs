//! test/start-lines.test.js: the lines of the opening part of `ksproxy start`: the table, its OPENING rows, its summary,
//! and the log lines with --log-format.
//!
//! Not here: "a kind that throws once its target is UP". Node's is a kind whose open gives notes that are no list; the
//! notes of an opened target are a list by their type.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl_rows.rs"]
mod kubectl;
#[path = "support/live_kind.rs"]
mod live_kind;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::sync::Arc;

use ksp_base::checks::Checked;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, CloseLimit, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed,
    RecordCtx, Secrets, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use ksp_wire::log_format::parse_log_format;
use serde_json::{Value, json};
use tokio::sync::watch;

use live_kind::{Control, LiveKind, kind_of};
use said_support::*;
use session::{Running, World};
use term::{Term, launch_many, plain, project};

const KIND_FAILED: &str = "an error stopped the open of this kind";

/// What the open of a `Steered` kind does beside that of the live kind.
enum Does {
    /// It waits until the gate is open.
    Waits(watch::Sender<bool>),
    Warns,
    Panics,
}

struct Steered {
    inner: LiveKind,
    does: Does,
}

impl Kind for Steered {
    fn names(&self) -> &'static Names {
        self.inner.names()
    }
    fn tool(&self) -> &'static Tool {
        self.inner.tool()
    }
    fn definition(&self) -> Value {
        self.inner.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        self.inner.tool_bullet()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        self.inner.validate(entry, place, ctx)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        self.inner.secrets(target)
    }
    fn opening_message(&self, target: &Object, ca: Option<&str>) -> String {
        self.inner.opening_message(target, ca)
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            match &self.does {
                Does::Panics => panic!("boom inside the kind"),
                Does::Waits(gate) => {
                    let mut gate = gate.subscribe();
                    let mut stop = ctx.stop.clone();
                    tokio::select! {
                        _ = gate.wait_for(|open| *open) => {}
                        _ = stop.wait_for(|stop| *stop) => {}
                    }
                }
                Does::Warns => {}
            }
            let mut opened = self.inner.open(target, ctx).await?;
            if matches!(self.does, Does::Warns) {
                opened.warn = Some("opened with a warning".to_owned());
            }
            Ok(opened)
        })
    }
    fn close_limit(&self) -> Option<CloseLimit> {
        self.inner.close_limit()
    }
    fn close<'a>(&'a self, opened: &'a Opened, env: &'a Env) -> Boxed<'a, ()> {
        self.inner.close(opened, env)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        self.inner.record(opened, ctx)
    }
    fn down_message(&self, target: &Object, state: &str, opened: &Opened) -> String {
        self.inner.down_message(target, state, opened)
    }
    fn back_message(&self) -> &'static str {
        self.inner.back_message()
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.inner.decide(target, input, env)
    }
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        self.inner.perform(target, decided, ctx)
    }
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        self.inner.probe(target, ctx)
    }
    fn agent_section(&self, target: &Object) -> String {
        self.inner.agent_section(target)
    }
}

struct Made {
    kinds: Arc<Kinds>,
    gate: watch::Sender<bool>,
}

// live, slow (its open waits for the gate), and thr (its open panics) before wrn (a warning in place of UP).
fn made() -> Made {
    let control = Arc::new(Control::default());
    let gate = watch::Sender::new(false);
    let steered = |inner: LiveKind, does: Does| Arc::new(Steered { inner, does }) as Arc<dyn Kind>;
    let kinds = kinds_with(vec![
        Arc::new(kind_of!("live", control.clone())),
        steered(kind_of!("slow", control.clone()), Does::Waits(gate.clone())),
        steered(kind_of!("thr", control.clone()), Does::Panics),
        steered(kind_of!("wrn", control), Does::Warns),
    ]);
    Made { kinds, gate }
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn begin(world: &World, made: &Made, options: StartOptions, opening_ms: u64) -> Running {
    let kinds = made.kinds.clone();
    session::run(&world.env, options, move |host: &mut Host| {
        host.kinds = kinds;
        host.limits.follow = std::time::Duration::from_millis(50);
        host.limits.opening_ms = opening_ms;
    })
}

const LATE: u64 = 600_000;

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_table_has_a_header_a_row_for_each_line_a_late_opening_row_and_the_summary_before_the_session_lines() {
    let world = world(json!({
        "live": [
            {"name": "l1", "description": "shop live", "allow": ["ping", "pong"]},
            {"name": "l2", "description": "no token", "allow": ["ping"], "tokenEnv": "LIVE_MISSING_TOKEN"},
            {"name": "l3", "allow": [], "say": "hello from l3"},
        ],
        "slow": [{"name": "s1", "description": "slow box", "allow": ["ping"]}],
    }));
    let made = made();
    let run = begin(&world, &made, all(), 0);
    until("the late OPENING row", || {
        has_row(&run.err.text(), "slow OPENING s1 slow box")
    })
    .await;
    made.gate.send_replace(true);
    run.ready().await;
    let err = run.err.text();
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines[0], "KIND  STATUS   NAME  DESCRIPTION  ALLOWED");
    assert!(has_row(&err, "live UP l1 shop live 2 rules"), "{err}");
    assert!(
        has_row(&err, "live SKIPPED l2 no token LIVE_MISSING_TOKEN is not set"),
        "{err}"
    );
    // A said line: an empty status, its text where the description begins.
    for line in [
        "live           l3    hello from l3",
        "live  WARN     l3                 allowlist is empty, every command will be refused",
        "live  UP       l3                 no rules",
        "slow  OPENING  s1    slow box",
    ] {
        assert!(lines.contains(&line), "{line:?} in {err}");
    }
    assert!(has_row(&err, "slow UP s1 slow box 1 rule"), "{err}");
    // A quick open has no OPENING row, and no row names the connection.
    assert!(!rows(&err).iter().any(|row| row.starts_with("live OPENING")), "{err}");
    assert!(!err.contains("a live object"), "{err}");
    let summary = "\n\n4 targets: 3 up, 1 skipped\n\n";
    let at = err.find(summary).expect("the summary");
    assert!(at > err.find("slow  UP").expect("the UP of s1"), "{err}");
    assert_eq!(err.matches("KIND  STATUS").count(), 1);
    assert_eq!(openings_of(&world.env, "l1"), ["a live object"]);
    assert_eq!(openings_of(&world.env, "s1"), ["a live object"]);
    let ups: Vec<(String, Option<String>, String)> = entries(&world.env, "target_up")
        .iter()
        .map(|up| {
            let description = up.get("description").map(js::to_text);
            (js::to_text(&up["target"]), description, js::to_text(&up["count"]))
        })
        .collect();
    let up = |target: &str, description: Option<&str>, count: &str| {
        (target.to_owned(), description.map(str::to_owned), count.to_owned())
    };
    assert_eq!(
        ups,
        [
            up("l1", Some("shop live"), "2 rules"),
            up("l3", None, "no rules"),
            up("s1", Some("slow box"), "1 rule"),
        ]
    );
    let (_, err) = stop(run).await;
    // After the table every line is a log line, with its time.
    let after = &err[err.find(summary).expect("the summary") + summary.len()..];
    let first = after.lines().next().expect("a line");
    assert_eq!(
        first.get(8..),
        Some("  --    session     CLOSING           Ctrl-C"),
        "{first:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_summary_counts_a_target_that_opened_with_only_a_warn_row_as_with_a_warning() {
    let world = world(json!({
        "live": [
            {"name": "l1", "description": "shop live", "allow": ["ping"]},
            {"name": "l2", "allow": ["ping"], "tokenEnv": "LIVE_MISSING_TOKEN"},
        ],
        "wrn": [{"name": "w1", "description": "warned", "allow": ["ping"]}],
    }));
    let run = begin(&world, &made(), all(), LATE);
    run.ready().await;
    let err = run.err.text();
    assert!(has_row(&err, "wrn WARN w1 opened with a warning"), "{err}");
    assert!(!rows(&err).iter().any(|row| row.starts_with("wrn UP")), "{err}");
    assert!(
        err.contains("\n\n3 targets: 1 up, 1 with a warning, 1 skipped\n\n"),
        "{err}"
    );
    assert_eq!(session_targets(&world.env), ["l1", "w1"]);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kind_whose_open_panics_skips_each_of_its_targets_with_a_fixed_text_and_the_run_ends() {
    let world = world(json!({
        "live": [{"name": "l1", "description": "shop live", "allow": ["ping"]}],
        "thr": [{"name": "t1", "description": "throws", "allow": ["ping"]}, {"name": "t2", "allow": ["ping"]}],
        "wrn": [{"name": "w1", "allow": ["ping"]}],
    }));
    let (code, _, err) = begin(&world, &made(), all(), LATE).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(has_row(&err, "live UP l1 shop live 1 rule"), "{err}");
    assert!(has_row(&err, &format!("thr SKIPPED t1 throws {KIND_FAILED}")), "{err}");
    assert!(has_row(&err, &format!("thr SKIPPED t2 {KIND_FAILED}")), "{err}");
    assert!(err.find("thr   SKIPPED  t1") < err.find("thr   SKIPPED  t2"), "{err}");
    // The run ends there: a target of a later kind is not opened and has no row.
    assert!(!err.contains("\nwrn "), "{err}");
    let closing = rows(&err);
    assert!(
        closing
            .iter()
            .any(|row| row.contains("CLOSING error: boom inside the kind")),
        "{err}"
    );
    // The rows do not say the error: only CLOSING does.
    assert_eq!(err.matches("boom inside the kind").count(), 1, "{err}");
    let skipped = |target: &str| (target.to_owned(), KIND_FAILED.to_owned());
    assert_eq!(said(&world.env, "target_skipped"), [skipped("t1"), skipped("t2")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_opens_before_the_opening_time_has_no_opening_row_and_no_description_no_column() {
    let first = world(json!({"live": [{"name": "l1", "allow": ["ping"]}]}));
    let run = begin(&first, &made(), all(), LATE);
    run.ready().await;
    let err = run.err.text();
    assert_eq!(
        err.split("\n\n").next(),
        Some("KIND  STATUS   NAME  ALLOWED\nlive  UP       l1    1 rule")
    );
    assert!(err.contains("\n\n1 target: 1 up\n\n"), "{err}");
    stop(run).await;

    // A late OPENING row of a target without a description ends after the name.
    let late = world(json!({"slow": [{"name": "s2", "allow": ["ping"]}]}));
    let made = made();
    let run = begin(&late, &made, all(), 20);
    until("the OPENING row", || has_row(&run.err.text(), "slow OPENING s2")).await;
    made.gate.send_replace(true);
    run.ready().await;
    let err = run.err.text();
    assert!(
        err.contains("\nslow  OPENING  s2\nslow  UP       s2    1 rule\n"),
        "{err:?}"
    );
    stop(run).await;
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ssh_target_and_a_cluster_with_a_tunnel_show_their_opening_rows_at_once() {
    let mut world = world(json!({}));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let lab = |name: &str| {
        json!({"name": name, "kubeconfig": kubeconfig, "proxyPort": free_port(), "description": "lab cluster",
            "allow": ["get ..."]})
    };
    let mut tunnelled = lab("tun");
    tunnelled["description"] = "tunnelled".into();
    tunnelled["tunnel"] = json!({"host": "tunhost", "localPort": free_port(), "remote": "127.0.0.1:6443"});
    let inventory = json!({"ssh": [web1()], "kubernetes": [lab("lab"), tunnelled]});
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    let mut env = world.env.clone();
    kubectl::with_kubectl(&world.folder, &mut env);
    world.env = env;
    let run = begin(&world, &made(), all(), LATE);
    run.ready().await;
    let err = run.err.text();
    assert!(has_row(&err, "ssh OPENING web1 web box"), "{err}");
    assert!(has_row(&err, "kube OPENING tun tunnelled"), "{err}");
    assert!(
        !rows(&err).iter().any(|row| row.starts_with("kube OPENING lab")),
        "{err}"
    );
    assert!(err.find("ssh   OPENING") < err.find("ssh   UP"), "{err}");
    assert!(has_row(&err, "ssh UP web1 web box 3 rules"), "{err}");
    assert!(has_row(&err, "kube UP lab lab cluster 1 rule"), "{err}");
    assert!(!err.contains("web1.example.com"), "{err}");
    assert!(err.contains("\n\n3 targets: 3 up\n\n"), "{err}");
    assert_eq!(openings_of(&world.env, "web1").len(), 1);
    assert!(openings_of(&world.env, "web1")[0].contains("web1.example.com"));
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_a_log_format_there_is_no_table_and_no_line_names_the_connection() {
    let world = world(json!({
        "ssh": [web1()],
        "live": [{"name": "l1", "description": "shop live", "allow": ["ping"]}, {"name": "l2", "allow": ["ping", "pong"]}],
    }));
    let format = |text: &str| StartOptions {
        all: true,
        log_format: Some(parse_log_format(text).expect("a format")),
        ..StartOptions::default()
    };
    let run = begin(&world, &made(), format("{status} {name} {command}"), LATE);
    run.ready().await;
    let err = run.err.text();
    assert!(!err.contains("KIND  STATUS"), "{err}");
    assert!(!err.contains(" target: ") && !err.contains(" targets: "), "{err}");
    let lines: Vec<String> = err
        .lines()
        .filter(|line| line.starts_with("OPENING ") || line.starts_with("UP "))
        .map(|line| rows(line).concat())
        .collect();
    assert_eq!(
        lines,
        [
            "OPENING web1 web box",
            "UP web1 web box, 3 rules",
            "UP l1 shop live, 1 rule",
            "UP l2 2 rules",
        ]
    );
    stop(run).await;

    let run = begin(&world, &made(), format("json"), 60_000);
    run.ready().await;
    let err = run.err.text();
    let lines: Vec<Value> = err
        .lines()
        .filter(|line| line.starts_with('{'))
        .map(|line| js::parse(line).expect("JSON"))
        .collect();
    let opening: Vec<(String, String)> = lines
        .iter()
        .filter(|entry| entry["event"] == "target_opening")
        .map(|entry| (js::to_text(&entry["target"]), js::to_text(&entry["message"])))
        .collect();
    // The log of the first run is followed from its end.
    assert_eq!(opening, [("web1".to_owned(), "web box".to_owned())]);
    let up = lines
        .iter()
        .find(|entry| entry["event"] == "target_up" && entry["target"] == "l1")
        .expect("the UP of l1");
    assert_eq!(
        (js::to_text(&up["description"]), js::to_text(&up["count"])),
        ("shop live".into(), "1 rule".into())
    );
    stop(run).await;
}

fn many(world: &World, made: &Made, every: bool, names: &[Option<&str>], opening_ms: u64) -> Term {
    let kinds = made.kinds.clone();
    launch_many(&world.env, names, every, all(), plain(), move |host: &mut Host, _| {
        host.kinds = kinds;
        host.limits.opening_ms = opening_ms;
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn several_projects_have_one_table_and_one_summary_before_the_session_lines() {
    let world = world(json!({}));
    project(
        &world,
        "shop",
        &json!({"live": [{"name": "l1", "description": "shop live", "allow": ["ping"]}]}),
    );
    project(
        &world,
        "ops",
        &json!({"live": [{"name": "l1", "description": "ops live", "allow": ["ping"]},
            {"name": "l2", "allow": ["ping"], "tokenEnv": "LIVE_MISSING_TOKEN"}]}),
    );
    let run = many(&world, &made(), false, &[Some("shop"), Some("ops")], 60_000);
    run.shows("[shop] Leave this running").await;
    run.shows("[ops] Leave this running").await;
    let err = run.err.text();
    assert_eq!(err.matches("KIND  STATUS").count(), 1);
    assert!(
        err.starts_with("KIND  STATUS   NAME     DESCRIPTION  ALLOWED\n"),
        "{err}"
    );
    assert!(has_row(&err, "live UP shop/l1 shop live 1 rule"), "{err}");
    assert!(has_row(&err, "live UP ops/l1 ops live 1 rule"), "{err}");
    assert!(
        has_row(&err, "live SKIPPED ops/l2 LIVE_MISSING_TOKEN is not set"),
        "{err}"
    );
    assert_eq!(err.matches(" targets: ").count(), 1);
    assert!(err.contains("\n\n3 targets: 2 up, 1 skipped\n\n"), "{err}");
    assert!(err.rfind("live  ") < err.find("3 targets:"), "{err}");
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_target_opens_ends_the_table_without_a_summary() {
    let held = world(json!({"live": [{"name": "h1", "description": "held", "allow": ["ping"], "hold": true}]}));
    let run = begin(&held, &made(), all(), 20);
    until("the OPENING row", || has_row(&run.err.text(), "live OPENING h1 held")).await;
    run.signals.send(Signal::Interrupt);
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(!err.contains(" target: ") && !err.contains(" targets: "), "{err}");
    let mut lines = err.lines().skip_while(|line| *line != "live  OPENING  h1    held");
    assert!(lines.next().is_some(), "{err}");
    let next = lines.next().expect("a line");
    assert_eq!(
        next.get(8..),
        Some("  live  h1          SKIPPED           stopped"),
        "{next:?}"
    );

    let none = world(json!({"live": [{"name": "l2", "allow": ["ping"], "tokenEnv": "LIVE_MISSING_TOKEN"}]}));
    let (code, _, err) = begin(&none, &made(), all(), LATE).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(has_row(&err, "live SKIPPED l2 LIVE_MISSING_TOKEN is not set"), "{err}");
    assert!(err.contains("nothing could be opened"), "{err}");
    assert!(!err.contains(" target: ") && !err.contains(" targets: "), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_fails_after_the_others_finished_ends_the_table_without_a_summary() {
    // As root a folder cannot be made unwritable.
    // SAFETY: geteuid only reads.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let world = world(json!({}));
    project(
        &world,
        "shop",
        &json!({"live": [{"name": "l1", "description": "shop live", "allow": ["ping"]}]}),
    );
    project(
        &world,
        "ops",
        &json!({"slow": [{"name": "s1", "description": "slow box", "allow": ["ping"]}]}),
    );
    let session_of = |name: &str| paths::session_dir(&paths::with_project(&world.env, Some(name))).expect("a folder");
    let (shop, ops) = (session_of("shop"), session_of("ops"));
    let made = made();
    let run = many(&world, &made, false, &[Some("shop"), Some("ops")], 60_000);
    // ops ends on its own: once s1 is up, its session folder can no longer be written.
    let folder = ops.clone();
    run.err.on_write(Box::new(move |text, _| {
        if has_row(text, "slow UP ops/s1 slow box 1 rule") {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500))?;
        }
        Ok(())
    }));
    // shop has written its session files, so its part of the table is done, before s1 opens.
    let record = format!("{shop}/session.json");
    run.until("shop to finish its part", |_| std::fs::metadata(&record).is_ok())
        .await;
    made.gate.send_replace(true);
    let (code, _, err) = run.ended().await;
    std::fs::set_permissions(&ops, std::fs::Permissions::from_mode(0o700)).expect("set");
    assert_eq!(code, Ok(1), "{err}");
    assert!(has_row(&err, "slow UP ops/s1 slow box 1 rule"), "{err}");
    assert!(
        rows(&err)
            .iter()
            .any(|row| row.starts_with("-- ops CLOSING error: EACCES")),
        "{err}"
    );
    assert!(!err.contains(" target: ") && !err.contains(" targets: "), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_one_project_that_opens_give_the_one_hint_for_every_project() {
    let world = world(json!({}));
    project(
        &world,
        "shop",
        &json!({"live": [{"name": "l1", "description": "shop live", "allow": ["ping"]}]}),
    );
    project(
        &world,
        "ops",
        &json!({"live": [{"name": "l2", "allow": ["ping"], "tokenEnv": "LIVE_MISSING_TOKEN"}]}),
    );
    let run = many(&world, &made(), true, &[None, Some("ops"), Some("shop")], 60_000);
    run.shows("[shop] Leave this running").await;
    run.shows("Connect your agent").await;
    let out = run.out.text();
    assert_eq!(out.matches("Connect your agent").count(), 1, "{out}");
    let hint = "Connect your agent (once): ksproxy mcp-template claude --all-projects\n";
    assert!(out.contains(hint), "{out}");
    assert_eq!(run.stop().await.0, Ok(0));
}

// A panic in one project of several: its own log says it and ends, the others stop for it, and nothing stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_panic_in_one_project_closes_it_and_stops_the_others() {
    let world = world(json!({}));
    project(
        &world,
        "shop",
        &json!({"live": [{"name": "l1", "description": "shop live", "allow": ["ping"]}]}),
    );
    project(&world, "ops", &json!({"thr": [{"name": "t1", "allow": ["ping"]}]}));
    let kinds = made().kinds;
    let projects = [Some("shop"), Some("ops")];
    let run = launch_many(&world.env, &projects, false, all(), plain(), move |host, _| {
        host.kinds = kinds
    });
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let closing = |name: &str, reason: &str| {
        err.lines()
            .any(|line| line.contains(name) && line.contains("CLOSING") && line.contains(reason))
    };
    assert!(closing("ops", "error: boom inside the kind"), "{err}");
    assert!(closing("shop", "another project stopped"), "{err}");
    for name in ["shop", "ops"] {
        assert!(!std::path::Path::new(&world.state(&format!("p/{name}/session/session.json"))).exists());
        let log = std::fs::read_to_string(world.state(&format!("p/{name}/logs/audit.log"))).expect("the log");
        assert!(log.contains("\"session_end\""), "{name}: {log}");
        let sockets = std::fs::read_dir(world.state(&format!("p/{name}/s"))).map_or(0, |found| found.count());
        assert_eq!(sockets, 0, "{name}");
    }
}
