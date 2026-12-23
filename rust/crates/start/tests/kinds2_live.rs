//! The cases of test/kind-live.test.js and test/kinds-echo.test.js that run `start`: a kind without a flag, and the
//! test kind echo as a whole session.
//!
//! Not here: the cases of the contract of a kind, of the lookups, of a said line, of `stopSignals`, of the usage, of the
//! flags that the command line reads and of `check`, which are of other parts.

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

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::checks::Checked;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx, Say,
    Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use ksp_inventory::select::Item;
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::{Named, Picker};
use serde_json::{Value, json};

use live_kind::{Control, LiveKind, kind_of, lock};
use said_support::*;
use session::{Running, World};
use term::{Shape, launch};

/// The live kind, which also keeps the `say` of its open and speaks through it from a probe.
struct Later {
    inner: LiveKind,
    kept: Mutex<Option<Say>>,
    says: Mutex<Option<String>>,
}

impl Kind for Later {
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
    fn opening_message(&self, target: &Object, ca: Option<&str>) -> String {
        self.inner.opening_message(target, ca)
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        *lock(&self.kept) = Some(ctx.say.clone());
        self.inner.open(target, ctx)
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
        if let (Some(say), Some(text)) = (lock(&self.kept).as_ref(), lock(&self.says).as_ref()) {
            say(&format!("{text} 1"), false);
        }
        self.inner.probe(target, ctx)
    }
    fn agent_section(&self, target: &Object) -> String {
        self.inner.agent_section(target)
    }
}

struct Live {
    world: World,
    control: Arc<Control>,
    kind: Arc<Later>,
    kinds: Arc<Kinds>,
}

// ssh web1 and the live target l1 with these fields.
fn live(more: Value) -> Live {
    let mut target = json!({"name": "l1", "description": "a live box", "allow": ["ping"]});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        target[&key] = value;
    }
    let mut world = world(json!({"ssh": [web1()], "live": [target]}));
    echo_ssh(&mut world);
    let control = Arc::new(Control::default());
    let kind = Arc::new(Later {
        inner: kind_of!("live", control.clone()),
        kept: Mutex::default(),
        says: Mutex::default(),
    });
    let kinds = kinds_with(vec![kind.clone()]);
    Live {
        world,
        control,
        kind,
        kinds,
    }
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn named(kinds: &[(&str, &[&str])]) -> StartOptions {
    let of = |(kind, names): &(&str, &[&str])| {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        ((*kind).to_owned(), names)
    };
    StartOptions {
        named: Named {
            kinds: kinds.iter().map(of).collect(),
            ports: None,
        },
        ..StartOptions::default()
    }
}

fn run(world: &World, kinds: &Arc<Kinds>, options: StartOptions, adjust: impl FnOnce(&mut Host)) -> Running {
    let kinds = kinds.clone();
    session::run(&world.env, options, move |host| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
        host.limits.opening_ms = 600_000;
        adjust(host);
    })
}

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

fn kinds_of(world: &World) -> Vec<String> {
    let session = world.session().expect("the session");
    let of = |t: &Value| format!("{}:{}", js::to_text(&t["kind"]), js::to_text(&t["name"]));
    session["targets"].as_array().expect("targets").iter().map(of).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_the_message_names_the_flags_of_the_kinds_that_have_one() {
    let made = live(json!({}));
    let (code, _, err) = run(&made.world, &made.kinds, StartOptions::default(), |_| {})
        .ended()
        .await;
    assert_eq!(code, Ok(1), "{err}");
    assert_eq!(
        err,
        "no targets selected: use --ssh, --kube, --local or --all when not running in a terminal\n"
    );
}

/// The title and the items of each question.
type Questions = Vec<(String, Vec<String>)>;

/// What the picker was asked, and what it answers.
struct Asked {
    asked: Arc<Mutex<Questions>>,
    answers: Mutex<Vec<Vec<usize>>>,
}

impl Picker for Asked {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let items = items
            .iter()
            .map(|item| format!("{} {}", item.label, item.hint.clone().unwrap_or_default()))
            .collect();
        lock(&self.asked).push((title.to_owned(), items));
        let answer = lock(&self.answers).remove(0);
        Box::pin(async move { Ok(Some(answer)) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn all_and_the_picker_open_a_target_of_a_kind_without_a_flag_and_the_flags_of_others_leave_it_out() {
    let made = live(json!({}));
    let started = run(&made.world, &made.kinds, all(), |_| {});
    started.ready().await;
    assert_eq!(kinds_of(&made.world), ["ssh:web1", "live:l1"]);
    let err = started.err.text();
    assert!(has_row(&err, "live UP l1 a live box 1 rule"), "{err}");
    // The open is quick, so no OPENING row; the connection is in the audit log, not on the screen.
    assert!(!rows(&err).iter().any(|row| row.starts_with("live OPENING")), "{err}");
    assert!(!err.contains("a live object"), "{err}");
    assert_eq!(openings_of(&made.world.env, "l1"), ["a live object"]);
    stop(started).await;
    assert_eq!(lock(&made.control.opened).len(), 1);

    let asked = Arc::new(Mutex::new(Vec::new()));
    let picker = Arc::new(Asked {
        asked: asked.clone(),
        answers: Mutex::new(vec![vec![1], vec![0]]),
    });
    let picked = run(&made.world, &made.kinds, StartOptions::default(), |host| {
        host.hooks.picker = Some(picker);
    });
    picked.ready().await;
    let items = |of: &[&str]| of.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        *lock(&asked),
        [
            (
                "Which kinds of proxy?".to_owned(),
                items(&["ssh 1 server(s)", "live 1 live target(s)"])
            ),
            ("Which live targets?".to_owned(), items(&["l1 a live box"])),
        ]
    );
    assert_eq!(kinds_of(&made.world), ["live:l1"]);
    stop(picked).await;

    let flagged = run(&made.world, &made.kinds, named(&[("ssh", &["web1"])]), |_| {});
    flagged.ready().await;
    assert_eq!(kinds_of(&made.world), ["ssh:web1"]);
    stop(flagged).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_an_open_that_waits_and_a_said_line_is_whole_and_cleaned_on_stderr_only() {
    let text = format!("the server says: {}\u{1b}[31mred\u{1b}[0m end", "word ".repeat(30));
    let made = live(json!({"name": "h1", "hold": true, "say": text}));
    let kinds = made.kinds.clone();
    let shape = Shape {
        columns: 60,
        ..Shape::default()
    };
    let started = launch(&made.world.env, all(), shape, move |host, _| {
        host.kinds = kinds;
        host.limits.opening_ms = 0;
    });
    until("the open to wait", || {
        lock(&made.control.holding).contains(&"h1".to_owned())
    })
    .await;
    let cleaned = format!("the server says: {}\\u001b[31mred\\u001b[0m end", "word ".repeat(30));
    // A line that a target says while the table runs is a row of the table with no status, never cut.
    let said = format!("live h1 {cleaned}");
    started
        .until("the said row", |term| has_row(&term.err.text(), &said))
        .await;
    assert!(
        !started.err.text().contains('\u{1b}'),
        "no control character reaches the terminal"
    );
    started
        .until("the OPENING row", |term| {
            has_row(&term.err.text(), "live OPENING h1 a live box")
        })
        .await;
    let err = started.err.text();
    assert!(!err.contains("a live object"), "{err}");
    for line in err.lines().filter(|line| !line.contains("the server says")) {
        assert!(line.chars().count() <= 60, "{line}");
    }
    started.signals.send(Signal::Interrupt);
    let (code, _, err) = started.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert_eq!(*lock(&made.control.aborted), ["h1"]);
    // A row that is no call has a blank id column.
    let skipped = err.lines().any(|line| {
        line.starts_with("          ") && rows(line.trim_start_matches(' ')).concat() == "live h1 SKIPPED sto…"
    });
    assert!(skipped, "{err}");
    assert!(
        err.lines()
            .any(|line| line.contains("CLOSING") && line.ends_with("Ctr…")),
        "{err}"
    );
    let audit = std::fs::read_to_string(made.world.state("logs/audit.log")).expect("the log");
    assert!(
        !audit.contains("the server says"),
        "a said line is never in the audit log"
    );
    assert!(
        audit.contains("\"event\":\"target_opening\",\"kind\":\"live\",\"target\":\"h1\""),
        "{audit}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kind_that_keeps_say_speaks_later_from_a_probe_on_stderr_and_never_in_the_log() {
    let made = live(json!({}));
    let started = run(&made.world, &made.kinds, all(), |_| {});
    started.ready().await;
    *lock(&made.kind.says) = Some("the live object says later".to_owned());
    until("a later said line", || {
        rows(&started.err.text())
            .iter()
            .any(|row| row == "live l1 the live object says later 1")
    })
    .await;
    *lock(&made.kind.says) = None;
    stop(started).await;
    assert!(!lock(&made.control.probes).is_empty());
    let audit = std::fs::read_to_string(made.world.state("logs/audit.log")).expect("the log");
    assert!(!audit.contains("says later"));
}

// --- test/kinds-echo.test.js ---

struct Echo {
    world: World,
    kinds: Arc<Kinds>,
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

// `echoWorld`: ssh web1, the cluster lab, the local folder infra and the echo target x.
fn echo() -> Echo {
    let mut world = world(json!({}));
    echo_ssh(&mut world);
    let proj = world.folder.at("proj");
    std::fs::create_dir_all(&proj).expect("the folder");
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let inventory = json!({"ssh": [web1()],
        "kubernetes": [{"name": "lab", "kubeconfig": kubeconfig, "proxyPort": free_port(), "description": "lab cluster",
            "allow": ["get ..."]}],
        "local": [{"name": "infra", "cwd": proj, "description": "a repo", "allow": ["ls ...", "cat *"]}],
        "echo": [{"name": "x", "description": "prints words", "allow": ["say *", "hello ..."]}]});
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    let mut env = world.env.clone();
    kubectl::with_kubectl(&world.folder, &mut env);
    world.env = env;
    let kinds = kinds_with(vec![Arc::new(EchoKind)]);
    Echo { world, kinds }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_with_the_flag_of_echo_opens_it_after_the_others_a_call_prints_the_words_and_it_closes() {
    let made = echo();
    let options = named(&[
        ("ssh", &["web1"]),
        ("kubernetes", &["lab"]),
        ("local", &["infra"]),
        ("echo", &["x"]),
    ]);
    let started = run(&made.world, &made.kinds, options, |_| {});
    started.ready().await;
    let err = started.err.text();
    assert!(!rows(&err).iter().any(|row| row.starts_with("echo OPENING")), "{err}");
    assert_eq!(openings_of(&made.world.env, "x"), ["prints the words of x"]);
    assert!(has_row(&err, "echo UP x prints words 2 rules"), "{err}");
    let at = |part: &str| rows(&err).iter().position(|row| row.starts_with(part)).expect("a row");
    assert!(at("loc UP infra a repo 2 rules") < at("echo UP x"), "{err}");

    let session = made.world.session().expect("the session");
    assert_eq!(
        kinds_of(&made.world),
        ["ssh:web1", "kubernetes:lab", "local:infra", "echo:x"]
    );
    assert_eq!(
        session["targets"][3],
        json!({"kind": "echo", "name": "x", "description": "prints words", "allow": ["say *", "hello ..."],
            "state": "up"})
    );
    until("READY", || {
        rows(&started.out.text())
            .iter()
            .any(|row| row.contains("READY 4 targets"))
    })
    .await;
    let dir = paths::session_dir(&made.world.env).expect("the folder");
    let agent = std::fs::read_to_string(format!("{dir}/AGENT.md")).expect("AGENT.md");
    assert!(
        agent.contains("- `echo_exec { target, command, timeout_seconds? }`"),
        "{agent}"
    );
    assert!(
        agent.contains("### echo target `x`\n- Tool: `echo_exec` with `target: \"x\"`"),
        "{agent}"
    );
    assert!(
        agent.find("### Local folder") < agent.find("### echo target"),
        "{agent}"
    );

    let (_, listed) = call(&made.world.env, &made.kinds, "list_targets", json!({})).await;
    let listed = js::parse(&listed).expect("JSON");
    assert_eq!(listed["targets"][3]["state"], "up");
    for command in ["say hello", "hello -v b c"] {
        let args = json!({"target": "x", "command": command});
        let (failed, text) = call(&made.world.env, &made.kinds, "echo_exec", args).await;
        assert!(!failed && text.contains(command), "{text}");
    }
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_of_echo_that_is_not_there_is_refused_and_all_opens_echo_too() {
    let made = echo();
    let wrong = run(&made.world, &made.kinds, named(&[("echo", &["nope"])]), |_| {});
    let (code, _, err) = wrong.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let want = "unknown echo target \"nope\"; known echo targets: x";
    assert!(err.lines().any(|line| line == want), "{err}");

    let started = run(&made.world, &made.kinds, all(), |_| {});
    started.ready().await;
    assert_eq!(
        kinds_of(&made.world),
        ["ssh:web1", "kubernetes:lab", "local:infra", "echo:x"]
    );
    stop(started).await;
}
