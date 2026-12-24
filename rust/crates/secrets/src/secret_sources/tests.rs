// test/secret-sources.test.js and test/secret-source-objects.test.js, and random runs of Node
// (tests/cases/secret_sources.mjs). The commands are real programs.

use super::*;
use crate::temp::Temp;
use crate::vault_access::VaultAccess;
use ksp_base::js;
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, Turn};
use serde_json::json;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
use std::time::Duration;
use tokio::sync::{Notify, watch};

const NAME: &str = "SHOP_DB_PASSWORD";
const VALUE: &str = "made-up-value-4711";

// What happens, in one order for the terminal, the store and `say`.
type Events = Arc<Mutex<Vec<Value>>>;

fn note(events: &Events, event: Value) {
    lock(events).push(event);
}

#[derive(Default)]
struct FakeTerminal {
    no_questions: bool,
    answers: Mutex<VecDeque<Option<String>>>,
    events: Events,
    turn: tokio::sync::Mutex<()>,
    entered: Mutex<usize>,
    // Called when a turn is asked for, before it is given.
    on_enter: Option<Hook>,
    // An answer waits for it.
    gate: Option<Arc<Notify>>,
    stopped: std::sync::atomic::AtomicBool,
}

impl FakeTerminal {
    fn inside(&self) -> bool {
        self.turn.try_lock().is_err()
    }
}

impl Exclusive for FakeTerminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

impl OwnerTerminal for FakeTerminal {
    fn can_ask(&self) -> bool {
        !self.no_questions
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        assert!(!hidden, "one question is no block");
        Box::pin(async {
            if let Some(on_enter) = &self.on_enter {
                on_enter("");
            }
            let held = self.turn.lock().await;
            *lock(&self.entered) += 1;
            Box::new(FakeTurn(self, held)) as Box<dyn Turn + '_>
        })
    }
    fn note(&self, _: &str) {}
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

struct FakeTurn<'a>(&'a FakeTerminal, #[allow(dead_code)] tokio::sync::MutexGuard<'a, ()>);

impl Turn for FakeTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, _: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            note(&self.0.events, json!(["ask", prompt]));
            if let Some(gate) = &self.0.gate {
                gate.notified().await;
            }
            match lock(&self.0.answers).pop_front().flatten() {
                Some(text) if text == "too long" => Typed::TooLong,
                Some(text) => Typed::Text(text),
                None => Typed::Cancelled,
            }
        })
    }
    fn note(&mut self, _: &str) {}
    fn ended(&self) -> bool {
        false
    }
}

struct FakeStore {
    terminal: Arc<FakeTerminal>,
    events: Events,
    items: Mutex<BTreeMap<String, Value>>,
    read_error: Option<&'static str>,
    write_error: Option<&'static str>,
    // Called at each use.
    on_use: Option<Hook>,
}

impl Store for FakeStore {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        Box::pin(async move {
            assert!(!self.terminal.inside(), "the store is never read inside the lock");
            note(&self.events, json!(["read", kind, name]));
            if let Some(on_use) = &self.on_use {
                on_use(name);
            }
            // As the real store, it lets others run.
            tokio::task::yield_now().await;
            if let Some(error) = self.read_error {
                return StoreRead::Failed {
                    error: error.to_owned(),
                    damaged: false,
                };
            }
            lock(&self.items)
                .get(name)
                .map_or(StoreRead::Missing, |value| StoreRead::Value {
                    value: value.clone(),
                    written: "2026-12-01".to_owned(),
                })
        })
    }

    fn item_path<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<String, String>> {
        unreachable!("the sources never ask for a file")
    }

    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>> {
        Box::pin(async move {
            assert!(!self.terminal.inside(), "the store is never written inside the lock");
            note(&self.events, json!(["write", kind, name, value]));
            if let Some(on_use) = &self.on_use {
                on_use(name);
            }
            if let Some(error) = self.write_error {
                return Err(error.to_owned());
            }
            lock(&self.items).insert(name.to_owned(), value.clone());
            Ok(())
        })
    }
}

// The project of a test; `make` gives its sources.
#[derive(Default)]
struct Project {
    held: Vec<(&'static str, &'static str)>,
    commands: Vec<(&'static str, Vec<&'static str>)>,
    command_env: Vec<(&'static str, String)>,
    items: Vec<(&'static str, Value)>,
    answers: Vec<Option<&'static str>>,
    no_questions: bool,
    never_ask: bool,
    read_error: Option<&'static str>,
    write_error: Option<&'static str>,
    no_terminal: bool,
    refs: Vec<(&'static str, Source)>,
    on_enter: Option<Hook>,
    on_use: Option<Hook>,
    gate: Option<Arc<Notify>>,
    stop: Option<Stop>,
}

struct Made {
    sources: SecretSources,
    terminal: Arc<FakeTerminal>,
    events: Events,
}

impl Made {
    fn events(&self) -> Vec<Value> {
        lock(&self.events).clone()
    }

    fn entered(&self) -> usize {
        *lock(&self.terminal.entered)
    }

    async fn lookup(&self, name: &str) -> Result<(String, String), NotFound> {
        plain(self.sources.lookup(name, "shop-db").await)
    }

    async fn read(&self, source: &Source) -> Result<(String, String), NotFound> {
        plain(self.sources.read(source, "shop-db", false).await)
    }
}

// Without the types that have no Debug, for a comparison.
fn plain(got: Result<Found, NotFound>) -> Result<(String, String), NotFound> {
    got.map(|found| (found.value, found.from))
}

fn value(value: &str, from: &str) -> Result<(String, String), NotFound> {
    Ok((value.to_owned(), from.to_owned()))
}

fn unasked<T>(error: &str) -> Result<T, NotFound> {
    Err(NotFound {
        error: error.to_owned(),
        unasked: true,
    })
}

fn path_env() -> Env {
    Env::from_iter([("PATH".to_owned(), std::env::var("PATH").unwrap())])
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn make(project: Project) -> Made {
    let events = Events::default();
    let terminal = Arc::new(FakeTerminal {
        no_questions: project.no_questions,
        answers: Mutex::new(project.answers.iter().map(|a| a.map(str::to_owned)).collect()),
        events: events.clone(),
        on_enter: project.on_enter,
        gate: project.gate,
        ..FakeTerminal::default()
    });
    let vault = Arc::new(FakeStore {
        terminal: terminal.clone(),
        events: events.clone(),
        items: Mutex::new(
            project
                .items
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        ),
        read_error: project.read_error,
        write_error: project.write_error,
        on_use: project.on_use,
    });
    let mut env = path_env();
    env.extend(
        project
            .command_env
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value)),
    );
    let mut with = Sources::new(vault, terminal.clone(), env);
    with.held = project
        .held
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect();
    with.commands = project
        .commands
        .iter()
        .map(|(name, words)| ((*name).to_owned(), owned(words)))
        .collect();
    with.ask = !project.never_ask;
    with.stop = project.stop;
    let told = events.clone();
    with.say = Some(Arc::new(move |text| note(&told, json!(["say", text]))));
    with.commands_on_terminal = !project.no_terminal;
    with.refs = project
        .refs
        .into_iter()
        .map(|(reference, source)| {
            let reference = reference.to_owned();
            let one = Reference {
                source,
                field: "credentials.password".to_owned(),
                fields: Vec::new(),
                whole: false,
            };
            (reference, one)
        })
        .collect();
    let mut sources = SecretSources::new(with);
    sources.now = || 1_797_897_600_000;
    Made {
        sources,
        terminal,
        events,
    }
}

const NONE: [&str; 0] = [];
const NOW_TEXT: &str = "2026-12-22T00:00:00.000Z";

fn origin(name: &str, source: &'static str, since: Option<&str>) -> Origin {
    Origin {
        name: name.to_owned(),
        source,
        since: since.map(str::to_owned),
    }
}

fn secret() -> Source {
    Source::Secret(NAME.to_owned())
}

fn bash(line: &str) -> Source {
    Source::Bash(line.to_owned())
}

#[tokio::test]
async fn random_projects_do_as_in_node() {
    let files = Temp::new();
    fs::write(files.join("good"), "line one\nline two\r\n").unwrap();
    fs::write(files.join("empty"), "\n").unwrap();
    fs::write(files.join("nul"), "a\0").unwrap();
    fs::write(files.join("large"), "x".repeat(65_537)).unwrap();
    fs::write(files.join("larger"), "x".repeat(65_539)).unwrap();
    fs::create_dir(files.join("folder")).unwrap();
    let mut command_env = path_env();
    for (name, value) in [
        ("BASH_ENV", "/nonexistent/env"),
        ("ENV", "/nonexistent/env"),
        ("SHOP", "lab"),
    ] {
        command_env.insert(name.to_owned(), value.to_owned());
    }
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/secret_sources.jsonl.gz").to_owned();
    // KSPROXY_SOURCES_CASES: a larger file of the same script, which is not kept.
    let file = fs::File::open(std::env::var("KSPROXY_SOURCES_CASES").unwrap_or(kept)).unwrap();
    let mut count = 0;
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        count += 1;
        let case = js::parse(&line.unwrap()).unwrap();
        let project = &case["project"];
        let is = |field: &str| project[field] == true;
        let texts = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|one| one.as_str().unwrap().to_owned())
                .collect()
        };
        let pairs = |field: &str| project[field].as_object().unwrap().clone().into_iter();
        let events = Events::default();
        let answers = project["answers"].as_array().unwrap();
        let terminal = Arc::new(FakeTerminal {
            no_questions: !is("canAsk"),
            answers: Mutex::new(answers.iter().map(|one| one.as_str().map(str::to_owned)).collect()),
            events: events.clone(),
            ..FakeTerminal::default()
        });
        let vault = Arc::new(FakeStore {
            terminal: terminal.clone(),
            events: events.clone(),
            items: Mutex::new(pairs("items").collect()),
            read_error: is("locked").then_some("the store is locked"),
            write_error: is("notWritten").then_some("the store cannot be written"),
            on_use: None,
        });
        let (send, stop) = watch::channel(false);
        let mut with = Sources::new(vault, terminal, command_env.clone());
        with.held = pairs("held")
            .map(|(name, value)| (name, value.as_str().unwrap().to_owned()))
            .collect();
        with.commands = pairs("commands").map(|(name, words)| (name, texts(&words))).collect();
        with.ask = is("ask");
        with.label = project["label"].as_str().unwrap().to_owned();
        with.stop = Some(stop);
        let told = events.clone();
        with.say = Some(Arc::new(move |text| note(&told, json!(["say", text]))));
        with.commands_on_terminal = is("commandsOnTerminal");
        for one in project["refs"].as_array().unwrap() {
            let (reference, one) = (one[0].as_str().unwrap().to_owned(), &one[1]);
            let text = |field: &str| one[field].as_str().unwrap().to_owned();
            let source = match text("from").as_str() {
                "secret" => Source::Secret(text("key")),
                "env" => Source::Env(text("key")),
                "file" => Source::File(files.join(&text("key"))),
                "bash" => Source::Bash(text("args")),
                _ => Source::Plain(text("value")),
            };
            let fields = one["fields"].as_array().unwrap().iter();
            let fields = fields.map(|pair| {
                (
                    pair[0].as_str().unwrap().to_owned(),
                    pair[1].as_str().unwrap().to_owned(),
                )
            });
            let one = Reference {
                source,
                field: text("field"),
                fields: fields.collect(),
                whole: one["whole"] == true,
            };
            with.refs.push((reference, one));
        }
        let mut sources = SecretSources::new(with);
        sources.now = || 0;
        for call in case["calls"].as_array().unwrap() {
            match call["f"].as_str().unwrap() {
                "lookup" => {
                    let got = sources
                        .lookup(call["name"].as_str().unwrap(), call["about"].as_str().unwrap())
                        .await;
                    let got = match got {
                        Ok(found) => json!({"value": found.value, "from": found.from}),
                        Err(missing) if missing.unasked => json!({"error": missing.error, "unasked": true}),
                        Err(missing) => json!({"error": missing.error}),
                    };
                    // As objects: Node writes `unasked` before `error` where the field is put before it.
                    assert_eq!(got, call["got"], "{case}");
                }
                "remember" => sources.remember(&texts(&call["names"])).await,
                "origins" => {
                    let got: Vec<Value> = sources
                        .origins(&texts(&call["skip"]))
                        .into_iter()
                        .map(|one| json!({"name": one.name, "source": one.source, "since": one.since}))
                        .collect();
                    assert_eq!(Value::from(got), call["got"], "{case}");
                }
                "clear" => sources.clear(),
                _ => {
                    send.send_replace(true);
                }
            }
        }
        assert_eq!(Value::from(lock(&events).clone()), case["events"], "{case}");
    }
    assert!(count >= 1500);
}

// Lookups of one name at once run one command, inside the lock, or outside it at a reconnect while another holds it.
#[tokio::test]
async fn one_command_for_lookups_at_once() {
    let temp = Temp::new();
    let log = temp.join("log");
    let line = "echo ran >> \"$LOG\"; echo from-command";
    for no_terminal in [false, true] {
        for source in [None, Some(bash(line))] {
            fs::write(&log, "").unwrap();
            let made = make(Project {
                commands: vec![(NAME, vec!["sh", "-c", line])],
                command_env: vec![("LOG", log.clone())],
                items: vec![(NAME, "from-store".into())],
                answers: vec![Some("typed")],
                no_terminal,
                ..Project::default()
            });
            let holder = match no_terminal {
                true => Some(made.terminal.exclusive(false).await),
                false => None,
            };
            let from = if source.is_some() { "bash" } else { "command" };
            let one = || async {
                match &source {
                    Some(source) => made.read(source).await,
                    None => made.lookup(NAME).await,
                }
            };
            let (first, second) = tokio::join!(one(), one());
            assert_eq!(
                (first, second),
                (value("from-command", from), value("from-command", from))
            );
            assert_eq!(one().await, value("from-command", from));
            assert_eq!(fs::read_to_string(&log).unwrap(), "ran\n");
            drop(holder);
            assert_eq!(made.entered(), 1, "the command, or the holder alone");
            assert!(made.events().is_empty(), "no store and no question");
        }
    }
}

// The question and the store are shared by an old field and a source object of one name, also when they ask at once.
#[tokio::test]
async fn one_question_for_a_name() {
    let made = make(Project {
        answers: vec![Some(VALUE)],
        refs: vec![("secret SHOP_DB_PASSWORD", secret())],
        ..Project::default()
    });
    let source = secret();
    let (one, two, three) = tokio::join!(
        made.lookup(NAME),
        made.read(&source),
        made.lookup("secret SHOP_DB_PASSWORD")
    );
    assert_eq!(
        [one, two, three],
        [value(VALUE, "typed"), value(VALUE, "typed"), value(VALUE, "typed")]
    );
    let asked = json!(["ask", format!("{NAME} for shop-db (hidden, Enter to skip): ")]);
    assert_eq!(made.events(), [json!(["read", "secret", NAME]), asked]);
    // Two calls at once write it once.
    let names = [NAME, "secret SHOP_DB_PASSWORD", "NEVER_LOOKED_UP"];
    tokio::join!(made.sources.remember(&names), made.sources.remember(&names));
    let told = [
        json!(["write", "secret", NAME, VALUE]),
        json!(["say", format!("remembered {NAME}")]),
    ];
    assert_eq!(made.events()[2..], told);
    assert_eq!(made.sources.origins(&NONE), [origin(NAME, "typed", Some(NOW_TEXT))]);
    made.sources.clear();
    assert!(made.sources.origins(&NONE).is_empty());
}

// A typed value is asked for one at a time; an answer that is too long is none.
#[tokio::test]
async fn questions_wait_for_each_other() {
    let made = make(Project {
        answers: vec![Some("one"), Some("too long")],
        ..Project::default()
    });
    // Which of the two is first is not fixed.
    let (one, two) = tokio::join!(made.lookup("A_TOKEN"), made.lookup("B_TOKEN"));
    let typed = [&one, &two]
        .into_iter()
        .filter(|got| **got == value("one", "typed"))
        .count();
    let refused = [no("A_TOKEN is not set"), no("B_TOKEN is not set")];
    assert_eq!((typed, refused.contains(&one) || refused.contains(&two)), (1, true));
    assert_eq!(made.entered(), 2);
}

// A stop that comes while a command or a question waits for the terminal, or while the store is read: nothing runs, and
// the name is not marked as one that could not be asked for, so no key alone is tried.
#[tokio::test]
async fn a_stop_meanwhile() {
    let marker = Temp::new();
    let ran = marker.join("ran");
    let touch: Vec<&'static str> = vec!["touch", ran.clone().leak()];
    for at in ["the lock of a command", "the lock of a question", "the store"] {
        let (send, stop) = watch::channel(false);
        let stops: Hook = Arc::new(move |_| {
            send.send_replace(true);
        });
        let made = make(Project {
            commands: if at == "the lock of a command" {
                vec![(NAME, touch.clone())]
            } else {
                Vec::new()
            },
            answers: vec![Some("typed")],
            no_questions: at == "the store",
            on_enter: (at != "the store").then(|| stops.clone()),
            on_use: (at == "the store").then_some(stops),
            stop: Some(stop),
            ..Project::default()
        });
        assert_eq!(made.lookup(NAME).await, no(format!("{NAME} is not set")), "{at}");
        assert!(!made.events().iter().any(|event| event[0] == "ask"), "{at}");
        assert_eq!(made.entered(), usize::from(at != "the store"));
        assert!(!fs::exists(&ran).unwrap());
    }
}

// A stop reaches a command that runs.
#[tokio::test]
async fn a_stop_ends_the_command() {
    let temp = Temp::new();
    let place = temp.join("started");
    let (send, stop) = watch::channel(false);
    let made = make(Project {
        stop: Some(stop),
        ..Project::default()
    });
    let source = bash(&format!("echo > {place}; exec sleep 60"));
    let stopping = async {
        while !fs::exists(&place).unwrap() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        send.send_replace(true);
    };
    let (got, ()) = tokio::join!(made.read(&source), stopping);
    assert_eq!(got, no("bash: the command failed (signal SIGKILL)"));
}

// A stop asked while the store was made or written: nothing is said, and the value has no date.
#[tokio::test]
async fn a_stop_during_the_write() {
    let (send, stop) = watch::channel(false);
    let made = make(Project {
        answers: vec![Some(VALUE)],
        write_error: Some("the store is locked"),
        on_use: Some(Arc::new(move |name| {
            // The first use is the read.
            static USES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            assert_eq!(name, NAME);
            if USES.fetch_add(1, Ordering::SeqCst) == 1 {
                send.send_replace(true);
            }
        })),
        stop: Some(stop),
        ..Project::default()
    });
    assert_eq!(made.lookup(NAME).await, value(VALUE, "typed"));
    made.sources.remember(&[NAME]).await;
    assert!(!made.events().iter().any(|event| event[0] == "say"));
    assert_eq!(made.sources.origins(&NONE), [origin(NAME, "typed", None)]);
}

// While a question waits: `origins` leaves the name out and waits for nothing, and `remember` waits for the answer.
#[tokio::test]
async fn a_lookup_that_still_runs() {
    let gate = Arc::new(Notify::new());
    let made = make(Project {
        answers: vec![Some(VALUE)],
        gate: Some(gate.clone()),
        ..Project::default()
    });
    let work = async {
        while made.events().len() < 2 {
            tokio::task::yield_now().await;
        }
        assert!(made.sources.origins(&NONE).is_empty());
        let ((), ()) = tokio::join!(made.sources.remember(&[NAME]), async { gate.notify_one() });
    };
    let (got, ()) = tokio::join!(made.lookup(NAME), work);
    assert_eq!(got, value(VALUE, "typed"));
    assert_eq!(
        made.events().last(),
        Some(&json!(["say", format!("remembered {NAME}")]))
    );
}

// A lookup that is dropped at its question gives the terminal back and keeps nothing: `remember` finds no value, and the
// next lookup asks anew.
#[tokio::test]
async fn a_dropped_lookup_keeps_nothing() {
    let gate = Arc::new(Notify::new());
    let made = make(Project {
        answers: vec![Some(VALUE)],
        gate: Some(gate.clone()),
        ..Project::default()
    });
    let dropped = tokio::time::timeout(Duration::from_millis(30), made.lookup(NAME)).await;
    assert!(dropped.is_err() && !made.terminal.inside());
    made.sources.remember(&["OTHER", NAME]).await;
    assert_eq!(made.events().len(), 2, "one read and one question");
    gate.notify_one();
    assert_eq!(made.lookup(NAME).await, value(VALUE, "typed"));
}

// What was typed for a name after its first lookup was dropped is remembered too.
#[tokio::test]
async fn a_name_is_remembered_after_a_dropped_lookup() {
    let gate = Arc::new(Notify::new());
    let made = make(Project {
        answers: vec![Some(VALUE)],
        gate: Some(gate.clone()),
        ..Project::default()
    });
    let dropped = tokio::time::timeout(Duration::from_millis(30), made.lookup(NAME)).await;
    assert!(dropped.is_err());
    made.sources.remember(&[NAME]).await;
    gate.notify_one();
    assert_eq!(made.lookup(NAME).await, value(VALUE, "typed"));
    made.sources.remember(&[NAME]).await;
    let told = [
        json!(["write", "secret", NAME, VALUE]),
        json!(["say", format!("remembered {NAME}")]),
    ];
    let events = made.events();
    assert_eq!(events[events.len() - 2..], told);
}

// Two targets with a plain user name each: each gets its own.
#[tokio::test]
async fn each_plain_user_is_its_own() {
    let user = |name: &str| Source::Plain(name.to_owned());
    let made = make(Project {
        refs: vec![("user (one)", user("report")), ("user (two)", user("admin"))],
        ..Project::default()
    });
    assert_eq!(made.lookup("user (one)").await, value("report", "plain"));
    assert_eq!(made.lookup("user (two)").await, value("admin", "plain"));
    assert_eq!(made.lookup("user (one)").await, value("report", "plain"));
}

// On the terminal a command is in the process group of ksproxy; at a reconnect it has one of its own, away from the
// terminal.
#[tokio::test]
async fn a_command_at_a_reconnect_is_away_from_the_terminal() {
    let line = "echo $(ps -o pgid= -p $$) $$";
    for no_terminal in [false, true] {
        let made = make(Project {
            commands: vec![(NAME, vec!["sh", "-c", line])],
            no_terminal,
            ..Project::default()
        });
        for got in [made.lookup(NAME).await, made.read(&bash(line)).await] {
            let (text, _) = got.unwrap();
            let (group, own) = text.split_once(' ').unwrap();
            assert_eq!(group == own, no_terminal, "{text}");
        }
    }
}

// What `bash` gets: the environment of a command without what changes what bash runs or prints, and no input without the
// terminal. A command of the inventory gets the environment as it is.
#[tokio::test]
async fn the_environment_of_bash() {
    let temp = Temp::new();
    let first = temp.join("first.sh");
    fs::write(&first, "echo from-bash-env\n").unwrap();
    let made = make(Project {
        held: vec![(NAME, VALUE)],
        commands: vec![("OTHER_TOKEN", vec!["printenv", "BASH_ENV"])],
        command_env: vec![
            ("BASH_ENV", first.clone()),
            ("ENV", first.clone()),
            ("SHELLOPTS", "xtrace".to_owned()),
            ("BASHOPTS", "extdebug".to_owned()),
            ("BASH_XTRACEFD", "1".to_owned()),
            ("SHOP", "lab".to_owned()),
        ],
        no_terminal: true,
        ..Project::default()
    });
    let line = format!("echo \"$SHOP[$BASH_ENV$ENV$BASH_XTRACEFD${NAME}]\"; cat");
    assert_eq!(made.read(&bash(&line)).await, value("lab[]", "bash"));
    assert_eq!(made.lookup("OTHER_TOKEN").await, value(&first, "command"));
    let none = make(Project {
        command_env: vec![("PATH", "/no/such/folder".to_owned())],
        ..Project::default()
    });
    assert_eq!(
        none.read(&bash("echo a")).await,
        no("bash: the command failed (it could not start)")
    );
}

// A failure of a file names no path; a pipe that nothing writes never blocks, and a link is followed.
#[tokio::test]
async fn the_content_of_a_file() {
    let temp = Temp::new();
    fs::write(temp.join("key"), "line one\nline two\n").unwrap();
    std::os::unix::fs::symlink(temp.join("key"), temp.join("link")).unwrap();
    let pipe = std::ffi::CString::new(temp.join("pipe")).unwrap();
    // SAFETY: mkfifo reads the text that the pointer names, which lives until it returns.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    let made = make(Project::default());
    for (file, want) in [
        ("link", value("line one\nline two", "file")),
        ("pipe", no("the file is not a regular file")),
        ("gone", no("the file cannot be read (ENOENT)")),
        ("key/under", no("the file cannot be read (ENOTDIR)")),
    ] {
        assert_eq!(made.read(&Source::File(temp.join(file))).await, want);
    }
    assert!(made.sources.origins(&NONE).is_empty() && made.events().is_empty());
}

// Through the real store: a value that was typed is remembered, and the next start finds it.
#[tokio::test]
async fn with_the_store_of_ksproxy() {
    let temp = Temp::new();
    let env = crate::fakes::env(&temp, &[]);
    let settings = crate::vault_access::Settings {
        platform: "darwin",
        ..crate::vault_access::Settings::default()
    };
    let answers = [Typed::Text(VALUE.to_owned())];
    let terminal = Arc::new(ksp_base::stand_ins::StandInTerminal::new(answers));
    let sources = |ask: bool| {
        let vault = VaultAccess::with(env.clone(), terminal.clone(), settings).unwrap();
        let mut with = Sources::new(Arc::new(vault), terminal.clone(), path_env());
        with.ask = ask;
        SecretSources::new(with)
    };
    let first = sources(true);
    assert_eq!(plain(first.lookup(NAME, "shop-db").await), value(VALUE, "typed"));
    first.remember(&[NAME]).await;
    let since = first.origins(&NONE)[0].since.clone();
    assert!(since.is_some());
    let next = sources(false);
    assert_eq!(plain(next.lookup(NAME, "shop-db").await), value(VALUE, "store"));
    assert_eq!(
        plain(next.lookup("OTHER", "shop-db").await),
        unasked("OTHER is not set")
    );
}

// start forgets the values of the variables once its targets are open (`held.clear()`).
#[tokio::test]
async fn a_forgotten_variable_is_not_given_again() {
    let project = Project {
        held: vec![(NAME, VALUE)],
        ..Project::default()
    };
    let made = make(project);
    assert_eq!(plain(made.sources.lookup(NAME, "web1").await), value(VALUE, "env"));
    made.sources.forget_held();
    made.sources.clear();
    assert!(made.sources.lookup(NAME, "web1").await.is_err());
}

// A stop of `start` ends the question of the store through the terminal a moment before its own flag turns: a write that
// failed at that stop says nothing.
#[tokio::test]
async fn a_write_that_the_stop_of_the_terminal_ended_is_not_said() {
    let terminal: Arc<std::sync::OnceLock<Arc<FakeTerminal>>> = Arc::default();
    let held = terminal.clone();
    let (_send, stop) = tokio::sync::watch::channel(false);
    let made = make(Project {
        answers: vec![Some(VALUE)],
        write_error: Some("the store is locked"),
        // The first use is the read, which finds nothing; then the value is typed and written.
        on_use: Some(Arc::new(move |_| {
            if let Some(terminal) = held.get()
                && lock(&terminal.events).iter().any(|event| event[0] == "write")
            {
                terminal.stop();
            }
        })),
        stop: Some(stop),
        ..Project::default()
    });
    assert!(terminal.set(made.terminal.clone()).is_ok());
    assert_eq!(made.lookup(NAME).await, value(VALUE, "typed"));
    made.sources.remember(&[NAME]).await;
    assert!(made.events().iter().any(|event| event[0] == "write"));
    assert!(
        !made.events().iter().any(|event| event[0] == "say"),
        "{:?}",
        made.events()
    );
}
