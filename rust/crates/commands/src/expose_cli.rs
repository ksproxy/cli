//! src/expose-cli.js: `ksproxy expose` serves targets of the running starts to the network. It opens no target and asks
//! for no password: as `ksproxy mcp`, it hands each call to the session that runs, and it takes the calls from the
//! network. Its own texts are here, in one place.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ksp_agent::expose::{Entry, Only, count_text, expose_problem, exposed_of, parse_expose};
use ksp_agent::mcp::{How, LoadInventory, OneProject, handle_message};
use ksp_base::audit::append_audit;
use ksp_base::checks::InventoryError;
use ksp_base::projects::project_names;
use ksp_base::traits::{Kinds, Stop};
use ksp_base::{Env, Object, js, paths, text};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_inventory::portforward::FORWARD_KEY;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::{
    Named, NotLoaded, choose_targets, load_project, running_session, served_envs, without_variables,
};
use ksp_wire::broker::Link;
use ksp_wire::listen::{Event, Handed, Limits, ListenOptions, Listener, Served};
use ksp_wire::listen_status::key_file;
use ksp_wire::listener_lines::{LISTEN, NO_TERMINAL, Plan, TerminalLines, check_listen};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::cli::Host;
use crate::cli::args::{names_flag, valued_flag};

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
    kinds.iter().any(|kind| {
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
    let named = Named {
        kinds: plan
            .named
            .iter()
            .filter_map(|(flag, names)| Some((kinds.by_flag(flag)?.names().key.to_owned(), names.clone())))
            .collect(),
        ports: plan.named.get(FORWARD_KEY).cloned(),
    };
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
        for kind in kinds.iter() {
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

// What expose serves, or the line that refuses it.
async fn exposed_projects(
    kinds: &Kinds,
    choice: Choice,
    plan: &ExposeArgs,
    env: &Env,
) -> Result<Result<Chosen, String>, String> {
    let (names, problem) = project_names(env);
    if let Some(problem) = problem {
        return Ok(Err(problem));
    }
    let flags = matches!(choice, Choice::Flags(_));
    if !flags && names.is_empty() {
        return Ok(Err(NO_INVENTORY.to_owned()));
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
                return Ok(Err(format!("{label}{error}")));
            }
            Err(NotLoaded::Other(error)) => return Err(error),
        }
    }
    if flags {
        match flag_entries(kinds, plan, &loaded).await? {
            Ok(made) => entries = Some(made),
            Err(error) => return Ok(Err(error)),
        }
    }
    if let Some(entries) = &entries {
        let inventories: HashMap<Option<String>, Object> = loaded
            .iter()
            .map(|(project, inventory)| (project.clone(), inventory.targets().clone()))
            .collect();
        if let Some(problem) = expose_problem(kinds, entries, &inventories) {
            return Ok(Err(text::sanitize_for_terminal(&problem)));
        }
    }
    loaded.retain(|(_, inventory)| has_targets(kinds, inventory));
    if loaded.is_empty() {
        return Ok(Err(NOTHING.to_owned()));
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
fn handle(host: &Host) -> ksp_wire::listen::Handle {
    let kinds = host.kinds.clone();
    let stderr = host.io.stderr.clone();
    Arc::new(move |handed: Handed| {
        let (kinds, stderr) = (kinds.clone(), stderr.clone());
        Box::pin(async move {
            let Handed {
                message,
                env,
                origin,
                stop,
                only,
            } = handed;
            answer(&kinds, &stderr, &message, &env, origin, stop, only).await
        })
    })
}

async fn answer(
    kinds: &Arc<Kinds>,
    stderr: &Arc<dyn Stream>,
    message: &Value,
    env: &Env,
    origin: Object,
    stop: Stop,
    only: Option<Only>,
) -> Option<Value> {
    let loaded = kinds.clone();
    let load = move |file: &str| -> Result<Object, InventoryError> {
        load_inventory(file, "ksproxy init", &loaded).map(|inventory| inventory.targets().clone())
    };
    let load: &LoadInventory = &load;
    let say = |line: &str| {
        stderr.write(line).ok();
    };
    let project = OneProject {
        kinds,
        link: &Link,
        env,
        load_inventory: load,
        stderr: &say,
        key_file: &key_file,
        only,
    };
    handle_message(message, &project, How::listener(origin, stop), false).await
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
        Err(error) => return refuse(&error),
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
    let bare = without_variables(env, &host.every_credential(env)?);
    let served = served_envs(kinds, &projects, &inventories, &bare);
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
        counted.push((project.clone(), count_text(kinds, &only, inventory.targets())));
        // With --all-projects --all the listener gets no `only` at all: its list of tools is then that of ksproxy mcp,
        // whatever the inventory file says by now, and a call reaches whatever the session holds.
        let env = served.get(project).cloned().unwrap_or_else(|| bare.clone());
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
        handle: handle(host),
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
        listener.close().await;
        return refuse(&refused);
    }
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
                host.err(&format!("ksproxy: could not write audit log: {error}"));
            }
        }
    };
    rows("session_exposed", &|count| format!("{count} on {at}"));
    let watch = said.watch_expiry(host.warn_every);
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
    let code = tokio::select! {
        biased;
        code = over.wait_for(Option::is_some) => code.ok().and_then(|code| *code).unwrap_or(1),
        () = signalled => 0,
        () = typed => 0,
    };
    drop(watch);
    listener.close().await;
    rows("session_unexposed", &|_| format!("no longer exposed on {at}"));
    Ok(code)
}
