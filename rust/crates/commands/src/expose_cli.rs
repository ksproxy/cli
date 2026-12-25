//! src/expose-cli.js: `ksproxy expose` serves targets of the running starts to the network. It opens no target and asks
//! for no password: as `ksproxy mcp`, it hands each call to the session that runs, and it takes the calls from the
//! network. Its own texts are here, in one place.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ksp_agent::expose::{Entry, count_text, expose_problem, exposed_of, parse_expose, unknown_kind};
use ksp_agent::mcp::{How, LoadInventory, OneProject, handle_message};
use ksp_base::audit::append_audit;
use ksp_base::checks::InventoryError;
use ksp_base::projects::project_names;
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, js, paths, text};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::{NotLoaded, choose_targets, load_project, running_session, served_envs, without_variables};
use ksp_wire::broker::Link;
use ksp_wire::listen::{Event, Handed, Limits, ListenOptions, Listener, Served};
use ksp_wire::listen_status::key_file;
use ksp_wire::listener_lines::{LISTEN, NO_TERMINAL, Plan, TerminalLines, check_listen};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::cli::args::{names_flag, valued_flag};
use crate::cli::{Host, named_of};
use crate::outer::caught;

pub const NEEDS_LISTEN: &str = "expose needs --listen HOST:PORT";
pub const NEEDS_WHAT: &str = "expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev";
const NOTHING_SELECTED: &str = "nothing selected";
const NO_INVENTORY: &str = "no inventory — run: ksproxy init";
const NOTHING: &str = "no project has anything to open";

pub fn list_and_flag(flag: &str) -> String {
    format!("a list and {flag} cannot be given together")
}

/// The words of expose, but for --project and --all-projects. A word that does not start with a dash is part of the
/// list.
#[derive(Debug, Default)]
pub struct ExposeArgs {
    pub words: Vec<String>,
    pub all: bool,
    /// The names of each kind flag of start that was given, by flag.
    pub named: BTreeMap<String, Vec<String>>,
    pub listen: Vec<String>,
    pub new_token: bool,
    /// `--tls-cert` and `--tls-key`.
    pub tls: Option<(String, String)>,
}

/// `parseExposeArgs`; `several`: more than one project. The error is the usage error.
pub fn parse_expose_args(args: &[String], kinds: &Kinds, several: bool) -> Result<ExposeArgs, String> {
    let flags: Vec<&str> = kinds.flagged().filter_map(|kind| kind.names().flag).collect();
    let mut plan = ExposeArgs::default();
    let (mut cert, mut key) = (None, None);
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        if let Some((flag, names)) = names_flag(args, &mut at, arg, &flags)? {
            plan.named.entry(flag).or_default().extend(names);
        } else if arg == "--all" {
            plan.all = true;
        } else if arg == "--new-token" {
            plan.new_token = true;
        } else if let Some((flag, joined)) = valued_flag(arg, &["--listen", "--tls-cert", "--tls-key"]) {
            let value = joined.or_else(|| {
                at += 1;
                args.get(at - 1).map(String::as_str)
            });
            let Some(value) = value.filter(|value| !value.is_empty()) else {
                let needs = if flag == "--listen" { "HOST:PORT" } else { "a file" };
                return Err(format!("{flag} needs {needs}"));
            };
            if flag == "--listen" {
                plan.listen.push(value.to_owned());
                continue;
            }
            let file = if flag == "--tls-cert" { &mut cert } else { &mut key };
            if file.replace(value.to_owned()).is_some() {
                return Err(format!("{flag} given twice"));
            }
        } else if arg.starts_with('-') {
            return Err(format!(
                "unknown option for expose: {}",
                text::sanitize_for_terminal(arg)
            ));
        } else {
            plan.words.push(arg.clone());
        }
    }
    if several && let Some(flag) = flags.iter().find(|flag| plan.named.contains_key(**flag)) {
        return Err(format!(
            "--{flag} names targets of one project; use it with a single --project"
        ));
    }
    plan.tls = match (cert, key) {
        (Some(cert), Some(key)) => Some((cert, key)),
        (None, None) => None,
        _ => return Err("--tls-cert and --tls-key go together".to_owned()),
    };
    Ok(plan)
}

/// What the line asks to serve.
pub enum Choice {
    /// The entries of a list.
    List(Vec<Entry>),
    /// `--all-projects --all`: every project that has an inventory, but those without any target.
    Every,
    /// The flags of start, for these projects.
    Flags(Vec<Option<String>>),
}

struct Chosen {
    /// None: everything of each project.
    entries: Option<Vec<Entry>>,
    /// The projects that have something exposed.
    projects: Vec<(Option<String>, Inventory)>,
}

fn has_targets(kinds: &Kinds, inventory: &Inventory) -> bool {
    inventory.kinds(kinds).iter().any(|kind| {
        let list = inventory.targets().get(kind.names().key).and_then(Value::as_array);
        list.is_some_and(|list| !list.is_empty())
    })
}

fn shown(project: Option<&str>) -> &str {
    project.unwrap_or(paths::PROJECT_DEFAULT)
}

// The entries that the flags stand for, those of a list that says the same. With --all and several projects, those
// without a target are left out, unless that leaves none.
async fn flag_entries(
    kinds: &Kinds,
    plan: &ExposeArgs,
    loaded: &[(Option<String>, Inventory)],
) -> Result<Result<Vec<Entry>, String>, String> {
    let mut words = Vec::new();
    let some = loaded.iter().any(|(_, inventory)| has_targets(kinds, inventory));
    let named = named_of(kinds, &plan.named);
    for (project, inventory) in loaded {
        let shown = shown(project.as_deref());
        if plan.all {
            if !some || has_targets(kinds, inventory) {
                words.push(shown.to_owned());
            }
            continue;
        }
        let picked = match choose_targets(kinds, inventory, false, &named, None).await {
            Ok(picked) => picked,
            Err(error) => return Ok(Err(text::sanitize_for_terminal(&error))),
        };
        for kind in inventory.kinds(kinds).iter() {
            let key = kind.names().key;
            let own = picked.targets.iter().filter(|(one, _)| one.names().key == key);
            words.extend(own.map(|(_, target)| {
                let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
                format!("{shown}/{key}/{name}")
            }));
        }
    }
    if words.is_empty() {
        return Ok(Err(NOTHING_SELECTED.to_owned()));
    }
    Ok(parse_expose(kinds, &words))
}

// Why nothing is served: the line that says it, and for a word that is no kind of target the usage after it.
enum Refusal {
    Line(String),
    Usage(String),
}

impl From<String> for Refusal {
    fn from(text: String) -> Refusal {
        Refusal::Line(text)
    }
}

// What expose serves, or why not.
async fn exposed_projects(
    kinds: &Kinds,
    choice: Choice,
    plan: &ExposeArgs,
    env: &Env,
) -> Result<Result<Chosen, Refusal>, String> {
    let (names, problem) = project_names(env);
    if let Some(problem) = problem {
        return Ok(Err(problem.into()));
    }
    let flags = matches!(choice, Choice::Flags(_));
    if !flags && names.is_empty() {
        return Ok(Err(NO_INVENTORY.to_owned().into()));
    }
    // A project of the flags that has no inventory file is loaded too: the load says so, as start does. One that a list
    // names is left to expose_problem, which says that there is no such project.
    let (wanted, mut entries) = match choice {
        Choice::Flags(projects) => (projects, None),
        Choice::Every => (names.clone(), None),
        Choice::List(entries) => {
            let listed = |name: &&Option<String>| entries.iter().any(|entry| &entry.project == *name);
            (names.iter().filter(listed).cloned().collect(), Some(entries))
        }
    };
    let mut loaded = Vec::new();
    for project in wanted {
        match load_project(kinds, project.as_deref(), env) {
            Ok(inventory) => loaded.push((project, inventory)),
            Err(NotLoaded::Inventory(error)) => {
                let label = if flags && !names.contains(&project) {
                    String::new()
                } else {
                    format!("[{}] ", shown(project.as_deref()))
                };
                return Ok(Err(format!("{label}{error}").into()));
            }
            Err(NotLoaded::Other(error)) => return Err(error),
        }
    }
    if flags {
        match flag_entries(kinds, plan, &loaded).await? {
            Ok(made) => entries = Some(made),
            Err(error) => return Ok(Err(error.into())),
        }
    }
    if let Some(entries) = &entries {
        let inventories: HashMap<Option<String>, (Kinds, Object)> = loaded
            .iter()
            .map(|(project, inventory)| {
                let own = (inventory.kinds(kinds), inventory.targets().clone());
                (project.clone(), own)
            })
            .collect();
        if let Some(word) = unknown_kind(kinds, entries, &inventories) {
            return Ok(Err(Refusal::Usage(text::sanitize_for_terminal(&word))));
        }
        if let Some(problem) = expose_problem(kinds, entries, &inventories) {
            return Ok(Err(text::sanitize_for_terminal(&problem).into()));
        }
    }
    loaded.retain(|(_, inventory)| has_targets(kinds, inventory));
    if loaded.is_empty() {
        return Ok(Err(NOTHING.to_owned().into()));
    }
    Ok(Ok(Chosen {
        entries,
        projects: loaded,
    }))
}

// The end of the run: the first code stays.
#[derive(Clone)]
struct End(Arc<watch::Sender<Option<i32>>>);

impl End {
    fn fire(&self, code: i32) {
        self.0.send_if_modified(|end| {
            let first = end.is_none();
            end.get_or_insert(code);
            first
        });
    }
}

// The answer of `work`, which runs in a task of its own: a panic of it ends expose, as an uncaught error does. The
// set ends the task when this future is dropped, as the listener does with a call that it leaves.
async fn guarded(
    work: impl Future<Output = Option<Value>> + Send + 'static,
    end: End,
    complain: Arc<dyn Fn(&str) + Send + Sync>,
) -> Option<Value> {
    let mut task = JoinSet::new();
    task.spawn(work);
    if let Some(Ok(answer)) = task.join_next().await {
        return answer;
    }
    complain(&format!("{LISTEN}error: internal error"));
    end.fire(1);
    None
}

// Writes a line; a stream that cannot take it ends the run with 1.
fn line_to(stream: &Arc<dyn Stream>, end: &End) -> Arc<dyn Fn(&str) + Send + Sync> {
    let (stream, end) = (stream.clone(), end.clone());
    Arc::new(move |text: &str| {
        if stream.write(&format!("{text}\n")).is_err() {
            end.fire(1);
        }
    })
}

// What the owner types in the terminal of the listener, line by line, as readline splits it.
async fn typed_lines(host: &Host, lines: &TerminalLines, bound: &[String]) {
    let input = host.input.clone().unwrap_or_else(ksp_start::input::Input::own);
    let Ok(mut keys) = input.keys() else {
        return;
    };
    let mut line = Vec::new();
    let mut after_return = false;
    loop {
        let piece = keys.next().await;
        let Some(piece) = piece.ok().filter(|piece| !piece.is_empty()) else {
            break;
        };
        for byte in piece.iter() {
            let second = after_return && *byte == b'\n';
            after_return = *byte == b'\r';
            if second {
                continue;
            }
            if matches!(byte, b'\n' | b'\r') {
                lines.typed(bound, &String::from_utf8_lossy(&line));
                line.clear();
            } else {
                line.push(*byte);
            }
        }
    }
    if !line.is_empty() {
        lines.typed(bound, &String::from_utf8_lossy(&line));
    }
}

// What answers a message of the listener: only the targets of its project that are exposed.
fn handle(host: &Host, end: End) -> ksp_wire::listen::Handle {
    let kinds = host.kinds.clone();
    let stderr = host.io.stderr.clone();
    let complain = line_to(&host.io.stderr, &end);
    Arc::new(move |handed: Handed| {
        let (kinds, stderr) = (kinds.clone(), stderr.clone());
        let (end, complain) = (end.clone(), complain.clone());
        let failed = end.clone();
        let work = async move { answer(&kinds, &stderr, &end, handed).await };
        Box::pin(guarded(work, failed, complain))
    })
}

async fn answer(kinds: &Arc<Kinds>, stderr: &Arc<dyn Stream>, end: &End, handed: Handed) -> Option<Value> {
    let Handed {
        message,
        env,
        origin,
        stop,
        only,
    } = handed;
    let loaded = kinds.clone();
    let load = move |file: &str| -> Result<(Kinds, Object), InventoryError> {
        load_inventory(file, "ksproxy init", &loaded).map(|i| (i.kinds(&loaded), i.targets().clone()))
    };
    let load: &LoadInventory = &load;
    let say = |line: &str| {
        if stderr.write(line).is_err() {
            end.fire(1);
        }
    };
    let project = OneProject {
        kinds,
        link: &Link,
        env: &env,
        load_inventory: load,
        stderr: &say,
        key_file: &key_file,
        only,
    };
    handle_message(&message, &project, How::listener(origin, stop), false).await
}

// The env that serves each project: less every credential variable of every inventory, also of one that is not named.
fn envs(
    host: &Host,
    env: &Env,
    projects: &[Option<String>],
    inventories: &[&Inventory],
) -> Result<HashMap<Option<String>, Env>, String> {
    let bare = without_variables(env, &host.every_credential(env)?);
    Ok(served_envs(&host.kinds, projects, inventories, &bare))
}

/// Runs `ksproxy expose` until a signal or a closed output, and gives the exit code. `env` is the root environment,
/// without a project.
pub(crate) async fn expose(host: &Host, choice: Choice, plan: ExposeArgs, env: &Env) -> Result<i32, String> {
    let kinds = &host.kinds;
    let refuse = |text: &str| {
        host.err(text);
        Ok(1)
    };
    let chosen = match exposed_projects(kinds, choice, &plan, env).await? {
        Ok(chosen) => chosen,
        Err(Refusal::Line(error)) => return refuse(&error),
        Err(Refusal::Usage(word)) => return Ok(host.usage_error(&word)),
    };
    let now = host.now.clone().unwrap_or_else(|| Arc::new(ksp_base::time::now_ms));
    // Only a standard output that is a terminal shows a new token.
    let terminal = host.io.stdout.is_tty();
    let wanted = Plan {
        listen: plan.listen.clone(),
        tls: plan.tls.clone(),
        new_token: plan.new_token,
    };
    let (addresses, tls) = match check_listen(&wanted, env, now(), terminal) {
        Ok(listening) => listening,
        Err(error) => return refuse(&error),
    };

    // Each project is served with the env less every credential variable of every inventory: a session holds its own.
    let projects: Vec<Option<String>> = chosen.projects.iter().map(|(project, _)| project.clone()).collect();
    let inventories: Vec<&Inventory> = chosen.projects.iter().map(|(_, inventory)| inventory).collect();
    let served = envs(host, env, &projects, &inventories)?;
    // The key file is kept from every target while expose runs, for every caller: listen.json names it.
    let key = match &plan.tls {
        Some((_, key)) => Some(js::path::resolve(&[key]).map_err(|error| js::system_error(&error, "uv_cwd", &[]))?),
        None => None,
    };
    let end = End(Arc::new(watch::Sender::new(None)));
    let said = TerminalLines {
        env: env.clone(),
        now: now.clone(),
        terminal,
        scheme: if tls.is_none() { "http" } else { "https" },
        projects: projects.clone(),
        show: line_to(&host.io.stdout, &end),
        complain: line_to(&host.io.stderr, &end),
    };
    let mut counted = Vec::new();
    let mut serving = HashMap::new();
    for (project, inventory) in &chosen.projects {
        let only = exposed_of(chosen.entries.as_deref(), project.as_deref())
            .unwrap_or_else(|| Arc::new(|_: &str, _: &str| false));
        counted.push((
            project.clone(),
            count_text(&inventory.kinds(kinds), &only, inventory.targets()),
        ));
        // With --all-projects --all the listener gets no `only` at all: its list of tools is then that of ksproxy mcp,
        // whatever the inventory file says by now, and a call reaches whatever the session holds.
        // Without an env of its own a project is not served: never with the env as it is.
        let Some(env) = served.get(project).cloned() else {
            continue;
        };
        serving.insert(
            project.clone(),
            Served {
                env: Arc::new(env),
                only: chosen.entries.is_some().then_some(only),
            },
        );
    }
    let signals = match &host.signals {
        Some(signals) => signals.clone(),
        None => ProcessSignals::listen().map_err(|error| error.to_string())?,
    };
    let mut heard = signals.subscribe();
    let counts: Vec<Value> = counted
        .iter()
        .map(|(project, targets)| json!({"project": shown(project.as_deref()), "targets": targets}))
        .collect();
    let on_event = {
        let said = said.clone();
        Arc::new(move |event: Event| {
            said.on_event(&event);
            Ok(())
        })
    };
    let started = Listener::start(ListenOptions {
        addresses,
        tls,
        projects: serving,
        counts: Some(counts.into()),
        key_file: key,
        env: env.clone(),
        handle: handle(host, end.clone()),
        on_event,
        now: now.clone(),
        limits: Limits::default(),
    })
    .await;
    let listener = match started {
        Ok(listener) => listener,
        Err(error) => return refuse(&format!("{LISTEN}cannot listen: {error}")),
    };
    let bound = listener.bound().to_vec();
    // A row in the log of each project that is exposed.
    let at = bound.join(", ");
    let rows = |event: &str, message: &dyn Fn(&str) -> String| {
        for (project, targets) in &counted {
            let own = paths::with_project(env, project.as_deref());
            let count = targets.split(':').next().unwrap_or_default();
            let written = || -> Result<(), String> {
                paths::ensure_dir(&paths::log_dir(&own)?)?;
                let mut entry = Object::new();
                entry.insert("event".into(), event.into());
                entry.insert("message".into(), message(count).into());
                append_audit(&paths::audit_log_path(&own)?, &entry)
            };
            if let Err(error) = written() {
                (said.complain)(&format!("ksproxy: could not write audit log: {error}"));
            }
        }
    };
    // After a panic the listener is closed and unexposed as at a stop, with 1.
    let exposed = AtomicBool::new(false);
    let ran = caught(async {
        said.listening(&bound);
        let show = |text: String| (said.show)(&text);
        for (project, targets) in &counted {
            show(format!("{LISTEN}{}: {targets}", shown(project.as_deref())));
        }
        for (project, _) in &counted {
            if running_session(project.as_deref(), env).is_none() {
                let name = shown(project.as_deref());
                show(format!(
                    "{LISTEN}{name} is not running: its calls are refused until you start it"
                ));
            }
        }
        // The token is read, and a new one made, only once this listener runs: an expose whose listener is refused never
        // touches the token of the one that runs.
        let refused = match said.token(&bound, plan.new_token) {
            Ok(true) => None,
            Ok(false) => Some(format!("{LISTEN}{NO_TERMINAL}")),
            Err(error) => Some(format!("{LISTEN}cannot listen: {error}")),
        };
        if let Some(refused) = refused {
            return Err(refused);
        }
        rows("session_exposed", &|count| format!("{count} on {at}"));
        exposed.store(true, Ordering::SeqCst);
        let _watch = said.watch_expiry(host.warn_every);
        let mut over = end.0.subscribe();
        let signalled = async {
            loop {
                match heard.recv().await {
                    Ok(Signal::Interrupt | Signal::Terminate | Signal::HangUp) => break,
                    Ok(Signal::Resize | Signal::Continue) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => std::future::pending().await,
                }
            }
        };
        let typed = async {
            if host
                .input_tty
                .unwrap_or_else(|| ksp_start::input::Input::own().is_tty())
            {
                typed_lines(host, &said, &bound).await;
            }
            std::future::pending::<()>().await;
        };
        Ok(tokio::select! {
            biased;
            code = over.wait_for(Option::is_some) => code.ok().and_then(|code| *code).unwrap_or(1),
            () = signalled => 0,
            () = typed => 0,
        })
    })
    .await;
    listener.close().await;
    if exposed.load(Ordering::SeqCst) {
        rows("session_unexposed", &|_| format!("no longer exposed on {at}"));
    }
    match ran {
        Some(Ok(code)) => Ok(code),
        Some(Err(refused)) => refuse(&refused),
        None => {
            host.err(&format!("{LISTEN}error: internal error"));
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use std::sync::Mutex;

    use super::*;

    #[tokio::test]
    async fn a_panic_that_nothing_catches_ends_it_with_1() {
        let end = End(Arc::new(watch::Sender::new(None)));
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = said.clone();
        let complain: Arc<dyn Fn(&str) + Send + Sync> =
            Arc::new(move |line: &str| into.lock().unwrap().push(line.to_owned()));
        let fine = guarded(async { Some(json!(1)) }, end.clone(), complain.clone()).await;
        assert_eq!((fine, *end.0.borrow()), (Some(json!(1)), None));
        let none = guarded(async { panic!("a value that is never printed") }, end.clone(), complain).await;
        assert_eq!((none, *end.0.borrow()), (None, Some(1)));
        assert_eq!(*said.lock().unwrap(), ["[listen] error: internal error"]);
    }

    #[test]
    fn no_project_is_served_with_a_credential_variable_of_any_inventory() {
        let base = format!("/tmp/ksc-envs-{}", tmp_names::tag());
        std::fs::create_dir_all(format!("{base}/cfg/projects")).unwrap();
        let write = |file: &str, key: &str| {
            let reviewer = json!({"baseUrl": "https://review.example.com/v1", "model": "test-model", "keyEnv": key});
            let text = js::stringify(&json!({"reviewers": {"r1": reviewer}}));
            std::fs::write(format!("{base}/{file}"), text).unwrap();
        };
        write("cfg/inventory.json", "SHOP_REVIEW_KEY");
        write("cfg/projects/ops.json", "OPS_REVIEW_KEY");
        let mut env = Env::new();
        env.insert("KSPROXY_CONFIG_DIR".into(), format!("{base}/cfg"));
        env.insert("KSPROXY_STATE_DIR".into(), format!("{base}/st"));
        for name in ["SHOP_REVIEW_KEY", "OPS_REVIEW_KEY", "PLAIN_VARIABLE"] {
            env.insert(name.into(), "made-up".into());
        }
        let host = Host::new(Arc::new(ksp_kinds::all()), ksp_start::io::Io::own());
        let own = load_project(&host.kinds, None, &env);
        let own = own.unwrap_or_else(|_| panic!("the inventory loads"));
        let served = envs(&host, &env, &[None], &[&own]).unwrap();
        std::fs::remove_dir_all(&base).ok();
        let served = &served[&None];
        assert!(served.contains_key("PLAIN_VARIABLE"));
        assert!(!served.contains_key("SHOP_REVIEW_KEY") && !served.contains_key("OPS_REVIEW_KEY"));
    }
}
