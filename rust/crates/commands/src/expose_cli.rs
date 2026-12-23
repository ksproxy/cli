//! src/expose-cli.js: `ksproxy expose`. It serves targets of the running starts to the network (`ksp_wire::listen`). It
//! opens no target and asks for no password: as `ksproxy mcp`, it hands each call to the session that runs, and it takes
//! the calls from the network. Its own texts are here.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use ksp_agent::expose::{Entry, Only, count_text, expose_problem, exposed_of, parse_expose};
use ksp_agent::mcp::{How, OneProject, handle_message};
use ksp_base::checks::InventoryError;
use ksp_base::traits::{Boxed, Hook, Kinds};
use ksp_base::{Env, Object, audit, js, paths, projects, text};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_start::input::Input;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::{self, Named, NotLoaded};
use ksp_wire::broker::Link;
use ksp_wire::listen::{Handed, Handle, Limits, ListenOptions, Listener, Served};
use ksp_wire::listen_status::key_file;
use ksp_wire::listener_lines::{LISTEN, NO_TERMINAL, Now, Plan, TerminalLines, WARN_EVERY, check_listen};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinSet;

use crate::cli::Host;
use crate::cli::args::{ALL_PROJECTS, Take, Taken, old_default_refusal, take_project};

const NEEDS_LISTEN: &str = "expose needs --listen HOST:PORT";
const NEEDS_WHAT: &str = "expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev";
const NOTHING_SELECTED: &str = "nothing selected";
const NO_INVENTORY: &str = "no inventory \u{2014} run: ksproxy init";
const NOTHING: &str = "no project has anything to open";

/// What a test replaces around `expose`, beside the `Host`.
pub struct Around {
    /// The clock, in milliseconds since 1970.
    pub now: Now,
    /// `host.limits.warnMs`.
    pub warn_every: Duration,
    /// Standard input, where the owner types `new-token` when it is a terminal.
    pub input: Input,
}

impl Around {
    /// Those of the process.
    pub fn own() -> Around {
        Around {
            now: Arc::new(ksp_base::time::now_ms),
            warn_every: WARN_EVERY,
            input: Input::own(),
        }
    }
}

// The words of expose, but for --project and --all-projects. A word that does not start with a dash is part of the list.
#[derive(Default)]
struct Words {
    list: Vec<String>,
    all: bool,
    // The names of each kind flag of start that was given, by flag.
    named: BTreeMap<String, Vec<String>>,
    listen: Vec<String>,
    new_token: bool,
    tls: Option<(String, String)>,
}

// `^(FLAG|...)(?:=(.*))?$`: the flag, and the value after "=". `.` takes no end of a line.
fn valued<'a, 'f>(word: &'a str, flags: &[&'f str]) -> Option<(&'f str, Option<&'a str>)> {
    flags.iter().find_map(|flag| {
        let rest = word.strip_prefix(flag)?;
        if rest.is_empty() {
            return Some((*flag, None));
        }
        let value = rest.strip_prefix('=')?;
        (!value.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some((*flag, Some(value)))
    })
}

// `parseExposeArgs`; `several` says that there is more than one project.
fn parse_words(args: &[String], kinds: &Kinds, several: bool) -> Result<Words, String> {
    let flags: Vec<&str> = kinds.flagged().filter_map(|kind| kind.names().flag).collect();
    let dashed: Vec<String> = flags.iter().map(|flag| format!("--{flag}")).collect();
    let dashed: Vec<&str> = dashed.iter().map(String::as_str).collect();
    let mut taken = Words::default();
    let (mut cert, mut key) = (None, None);
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        if let Some((flag, joined)) = valued(arg, &dashed) {
            let Some(value) = joined.or_else(|| words.next().map(String::as_str)) else {
                return Err(format!("{flag} needs a comma-separated list of names"));
            };
            let names = value.split(',').map(js::trim).filter(|name| !name.is_empty());
            let flag = flag.trim_start_matches('-').to_owned();
            taken.named.entry(flag).or_default().extend(names.map(str::to_owned));
        } else if arg == "--all" {
            taken.all = true;
        } else if arg == "--new-token" {
            taken.new_token = true;
        } else if let Some((flag, joined)) = valued(arg, &["--listen", "--tls-cert", "--tls-key"]) {
            let value = joined.or_else(|| words.next().map(String::as_str));
            let Some(value) = value.filter(|value| !value.is_empty()) else {
                let needs = if flag == "--listen" { "HOST:PORT" } else { "a file" };
                return Err(format!("{flag} needs {needs}"));
            };
            let file = match flag {
                "--listen" => {
                    taken.listen.push(value.to_owned());
                    continue;
                }
                "--tls-cert" => &mut cert,
                _ => &mut key,
            };
            if file.replace(value.to_owned()).is_some() {
                return Err(format!("{flag} given twice"));
            }
        } else if arg.starts_with('-') {
            return Err(format!(
                "unknown option for expose: {}",
                text::sanitize_for_terminal(arg)
            ));
        } else {
            taken.list.push(arg.clone());
        }
    }
    if several && let Some(flag) = flags.iter().find(|flag| taken.named.contains_key(**flag)) {
        return Err(format!(
            "--{flag} names targets of one project; use it with a single --project"
        ));
    }
    taken.tls = match (cert, key) {
        (Some(cert), Some(key)) => Some((cert, key)),
        (None, None) => None,
        _ => return Err("--tls-cert and --tls-key go together".into()),
    };
    Ok(taken)
}

// What is asked for: a list, or the flags of start for the projects that they name, `--all-projects --all` being
// everything.
enum Choice {
    List(Vec<Entry>),
    Flags(Vec<Option<String>>),
    Everything,
}

// Why it ends before it listens: a line that is printed, or what the command line ends with.
enum Stopped {
    Refused(String),
    Failed(String),
}

impl From<String> for Stopped {
    fn from(error: String) -> Stopped {
        Stopped::Failed(error)
    }
}

// One project that has something exposed.
struct Exposed {
    project: Option<String>,
    inventory: Inventory,
    only: Only,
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

// The entries that the flags stand for, those of a list that says the same: each whole project with --all, else the
// targets that the kind flags name in the one project, found as start finds them. With --all and several projects, those
// without a target are left out, unless that leaves none: start takes one with only ports of the owner.
async fn flag_entries(
    kinds: &Kinds,
    words: &Words,
    loaded: &[(Option<String>, Inventory)],
) -> Result<Vec<Entry>, Stopped> {
    let mut named = Named::default();
    for kind in kinds.flagged() {
        let names = kind.names();
        if let Some(given) = names.flag.and_then(|flag| words.named.get(flag)) {
            named.kinds.insert(names.key.to_owned(), given.clone());
        }
    }
    let with_targets = loaded.iter().any(|(_, inventory)| has_targets(kinds, inventory));
    let mut list = Vec::new();
    for (project, inventory) in loaded {
        let shown = shown(project.as_deref());
        if words.all {
            if !with_targets || has_targets(kinds, inventory) {
                list.push(shown.to_owned());
            }
            continue;
        }
        let picked = targets::choose_targets(kinds, inventory, false, &named, None).await;
        let picked = picked.map_err(|error| Stopped::Refused(text::sanitize_for_terminal(&error)))?;
        for (kind, target) in &picked.targets {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            list.push(format!("{shown}/{}/{name}", kind.names().key));
        }
    }
    if list.is_empty() {
        return Err(Stopped::Refused(NOTHING_SELECTED.into()));
    }
    parse_expose(kinds, &list).map_err(Stopped::Failed)
}

// What expose serves, and the entries that say it; None: everything.
async fn exposed_projects(
    kinds: &Kinds,
    choice: &Choice,
    words: &Words,
    env: &Env,
) -> Result<(Option<Vec<Entry>>, Vec<Exposed>), Stopped> {
    let (found, problem) = projects::project_names(env);
    if let Some(problem) = problem {
        return Err(Stopped::Refused(problem));
    }
    // A project of the flags that has no inventory file is loaded too: the load says so, as start does. One that a list
    // names is left to expose_problem, which says that there is no such project.
    let wanted: Vec<Option<String>> = match choice {
        Choice::Flags(projects) => projects.clone(),
        _ if found.is_empty() => return Err(Stopped::Refused(NO_INVENTORY.into())),
        Choice::Everything => found.clone(),
        Choice::List(entries) => found
            .iter()
            .filter(|name| entries.iter().any(|entry| entry.project == **name))
            .cloned()
            .collect(),
    };
    let mut loaded = Vec::new();
    for project in wanted {
        match targets::load_project(kinds, project.as_deref(), env) {
            Ok(inventory) => loaded.push((project, inventory)),
            Err(NotLoaded::Other(error)) => return Err(Stopped::Failed(error)),
            Err(NotLoaded::Inventory(error)) => {
                let label = if matches!(choice, Choice::Flags(_)) && !found.contains(&project) {
                    String::new()
                } else {
                    format!("[{}] ", shown(project.as_deref()))
                };
                return Err(Stopped::Refused(format!("{label}{error}")));
            }
        }
    }
    let entries = match choice {
        Choice::List(entries) => Some(entries.clone()),
        Choice::Flags(_) => Some(flag_entries(kinds, words, &loaded).await?),
        Choice::Everything => None,
    };
    if let Some(entries) = &entries {
        let inventories: HashMap<Option<String>, Object> = loaded
            .iter()
            .map(|(project, inventory)| (project.clone(), inventory.targets().clone()))
            .collect();
        if let Some(problem) = expose_problem(kinds, entries, &inventories) {
            return Err(Stopped::Refused(text::sanitize_for_terminal(&problem)));
        }
    }
    let exposed: Vec<Exposed> = loaded
        .into_iter()
        .filter(|(_, inventory)| has_targets(kinds, inventory))
        .map(|(project, inventory)| {
            // A project of which nothing is named shows nothing.
            let only = exposed_of(entries.as_deref(), project.as_deref());
            let only = only.unwrap_or_else(|| Arc::new(|_, _| false));
            Exposed {
                project,
                inventory,
                only,
            }
        })
        .collect();
    if exposed.is_empty() {
        return Err(Stopped::Refused(NOTHING.into()));
    }
    Ok((entries, exposed))
}

// The first end that is asked for is the one.
#[derive(Clone)]
struct End(watch::Sender<Option<i32>>);

impl End {
    fn with(&self, code: i32) {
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
    complain: Hook,
) -> Option<Value> {
    let mut task = JoinSet::new();
    task.spawn(work);
    if let Some(Ok(answer)) = task.join_next().await {
        return answer;
    }
    complain(&format!("{LISTEN}error: internal error"));
    end.with(1);
    None
}

// What answers a message of the listener: the project of its path, only what of it is exposed, as ksproxy mcp does.
fn answering(kinds: Arc<Kinds>, stderr: Hook, end: End, complain: Hook) -> Handle {
    Arc::new(move |handed: Handed| -> Boxed<'static, Option<Value>> {
        let (kinds, stderr) = (kinds.clone(), stderr.clone());
        let work = async move {
            let loading = kinds.clone();
            let load = move |file: &str| -> Result<Object, InventoryError> {
                load_inventory(file, "ksproxy init", &loading).map(|inventory| inventory.targets().clone())
            };
            let say = |line: &str| stderr(line);
            let backend = OneProject {
                kinds: &kinds,
                link: &Link,
                env: &handed.env,
                load_inventory: &load,
                stderr: &say,
                key_file: &key_file,
                only: handed.only,
            };
            let how = How::listener(handed.origin, handed.stop);
            handle_message(&handed.message, &backend, how, false).await
        };
        Box::pin(guarded(work, end.clone(), complain.clone()))
    })
}

/// `expose` of src/cli.js and src/expose-cli.js, with the words after `expose` and the root environment: it runs until a
/// signal, a closed output or an error of its own, and gives the exit code.
pub async fn expose(host: &Host, args: &[String], env: &Env, around: Around) -> Result<i32, String> {
    let take = Take {
        list: true,
        env: Some(env),
        all_projects: true,
        ..Take::default()
    };
    let taken = match take_project(args, take) {
        Ok(taken) => taken,
        Err(message) => return Ok(host.usage_error(&message)),
    };
    let kinds = &host.kinds;
    let several = taken.all_projects || taken.projects.len() > 1;
    let words = match parse_words(&taken.rest, kinds, several) {
        Ok(words) => words,
        Err(message) => return Ok(host.usage_error(&message)),
    };
    let choice = match choice_of(host, args, &taken, &words, env)? {
        Ok(choice) => choice,
        Err(code) => return Ok(code),
    };
    match serve(host, &choice, &words, env, around).await {
        Ok(code) => Ok(code),
        Err(Stopped::Refused(line)) => {
            host.err(&line);
            Ok(1)
        }
        Err(Stopped::Failed(error)) => Err(error),
    }
}

// What the words ask for, or the exit code once it was said why they are not taken.
fn choice_of(
    host: &Host,
    args: &[String],
    taken: &Taken,
    words: &Words,
    env: &Env,
) -> Result<Result<Choice, i32>, String> {
    let needs = if words.listen.is_empty() {
        Some(NEEDS_LISTEN)
    } else if !words.all && words.named.is_empty() && words.list.is_empty() {
        Some(NEEDS_WHAT)
    } else {
        None
    };
    if let Some(needs) = needs {
        host.err(needs);
        return Ok(Err(1));
    }
    let choice = if words.list.is_empty() {
        if taken.all_projects {
            // Without --all there are kind flags, and those were refused beside several projects.
            Choice::Everything
        } else {
            Choice::Flags(taken.projects.clone())
        }
    } else {
        let mut flags: Vec<String> = ["--all", ALL_PROJECTS, "--project"].map(str::to_owned).into();
        flags.extend(
            host.kinds
                .flagged()
                .filter_map(|kind| kind.names().flag)
                .map(|flag| format!("--{flag}")),
        );
        let beside = args
            .iter()
            .map(|arg| arg.split('=').next().unwrap_or_default())
            .find(|arg| flags.iter().any(|flag| flag == arg));
        if let Some(beside) = beside {
            return Ok(Err(
                host.usage_error(&format!("a list and {beside} cannot be given together"))
            ));
        }
        match parse_expose(&host.kinds, &words.list) {
            Ok(entries) => Choice::List(entries),
            Err(message) => return Ok(Err(host.usage_error(&text::sanitize_for_terminal(&message)))),
        }
    };
    // As for start, a line that does not say default is not refused for an old project of that name: the flags then
    // mean inventory.json, and take_project has refused --project default.
    let has_default = match &choice {
        Choice::Everything => projects::project_names(env).0.contains(&None),
        Choice::List(entries) => entries.iter().any(|entry| entry.project.is_none()),
        Choice::Flags(_) => false,
    };
    if has_default && let Some(old) = old_default_refusal(env)? {
        return Ok(Err(host.usage_error(&old)));
    }
    Ok(Ok(choice))
}

// A row in the log of each project that is exposed.
fn rows(host: &Host, env: &Env, counted: &[(Option<String>, String)], event: &str, message: impl Fn(&str) -> String) {
    for (project, targets) in counted {
        let own = paths::with_project(env, project.as_deref());
        let count = targets.split(':').next().unwrap_or_default();
        let written = paths::log_dir(&own)
            .and_then(|folder| paths::ensure_dir(&folder))
            .and_then(|()| paths::audit_log_path(&own))
            .and_then(|file| {
                let mut entry = Object::new();
                entry.insert("event".into(), event.into());
                entry.insert("message".into(), message(count).into());
                audit::append_audit(&file, &entry)
            });
        if let Err(error) = written {
            host.err(&format!("ksproxy: could not write audit log: {error}"));
        }
    }
}

// The env that serves each project: less every credential variable of every inventory, also of one that is not named.
fn envs(
    host: &Host,
    env: &Env,
    projects: &[Option<String>],
    inventories: &[&Inventory],
) -> Result<HashMap<Option<String>, Env>, String> {
    let bare = targets::without_variables(env, &host.every_credential(env)?);
    Ok(targets::served_envs(&host.kinds, projects, inventories, &bare))
}

async fn serve(host: &Host, choice: &Choice, words: &Words, env: &Env, around: Around) -> Result<i32, Stopped> {
    let kinds = &host.kinds;
    let (entries, exposed) = exposed_projects(kinds, choice, words, env).await?;
    // Only a standard output that is a terminal shows a new token.
    let terminal = host.io.stdout.is_tty();
    let plan = Plan {
        listen: words.listen.clone(),
        tls: words.tls.clone(),
        new_token: words.new_token,
    };
    let (addresses, tls) = check_listen(&plan, env, (around.now)(), terminal).map_err(Stopped::Refused)?;

    // Each project is served with the env less every credential variable of every inventory: a session holds its own.
    let names: Vec<Option<String>> = exposed.iter().map(|one| one.project.clone()).collect();
    let inventories: Vec<&Inventory> = exposed.iter().map(|one| &one.inventory).collect();
    let mut served = envs(host, env, &names, &inventories)?;
    // The key file is kept from every target while expose runs, for every caller: listen.json names it.
    let key = match &plan.tls {
        Some((_, key)) => Some(js::path::resolve(&[key]).map_err(|error| js::system_error(&error, "uv_cwd", &[]))?),
        None => None,
    };
    let counted: Vec<(Option<String>, String)> = exposed
        .iter()
        .map(|one| {
            let count = count_text(kinds, &one.only, one.inventory.targets());
            (one.project.clone(), count)
        })
        .collect();

    // A line that cannot be written ends expose, as a closed output does.
    let end = End(watch::Sender::new(None));
    let writer = |stream: Arc<dyn Stream>| -> Hook {
        let end = end.clone();
        Arc::new(move |line: &str| {
            if stream.write(&format!("{line}\n")).is_err() {
                end.with(1);
            }
        })
    };
    let show = writer(host.io.stdout.clone());
    let complain = writer(host.io.stderr.clone());
    // What a call says beside its answer, with its own end of line.
    let say: Hook = {
        let (stream, end) = (host.io.stderr.clone(), end.clone());
        Arc::new(move |text: &str| {
            if stream.write(text).is_err() {
                end.with(1);
            }
        })
    };
    let said = TerminalLines {
        env: env.clone(),
        now: around.now.clone(),
        terminal,
        scheme: if tls.is_some() { "https" } else { "http" },
        projects: names.clone(),
        show: show.clone(),
        complain: complain.clone(),
    };

    // The signals are heard from before anything listens.
    let signals = match &host.signals {
        Some(signals) => signals.clone(),
        None => ProcessSignals::listen().map_err(|error| Stopped::Failed(error.to_string()))?,
    };
    let mut heard = signals.subscribe();
    let on_event = said.clone();
    // With --all-projects --all the listener gets no only at all: its list of tools is then that of ksproxy mcp,
    // whatever the inventory file says by now, and a call reaches whatever the session holds.
    let listened = exposed
        .iter()
        .filter_map(|one| {
            let project = one.project.clone();
            // Without one the project is not served: never with the env as it is.
            let env = served.remove(&project)?;
            let only = entries.is_some().then(|| one.only.clone());
            Some((
                project,
                Served {
                    env: Arc::new(env),
                    only,
                },
            ))
        })
        .collect();
    let counts: Vec<Value> = counted
        .iter()
        .map(|(project, targets)| json!({"project": shown(project.as_deref()), "targets": targets}))
        .collect();
    let listener = Listener::start(ListenOptions {
        addresses,
        tls,
        projects: listened,
        counts: Some(counts.into()),
        key_file: key,
        env: env.clone(),
        handle: answering(kinds.clone(), say, end.clone(), complain.clone()),
        on_event: Arc::new(move |event| {
            on_event.on_event(&event);
            Ok(())
        }),
        now: around.now.clone(),
        limits: Limits::default(),
    })
    .await
    .map_err(|error| Stopped::Refused(format!("{LISTEN}cannot listen: {error}")))?;

    said.listening(listener.bound());
    for (project, targets) in &counted {
        show(&format!("{LISTEN}{}: {targets}", shown(project.as_deref())));
    }
    for (project, _) in &counted {
        if targets::running_session(project.as_deref(), env).is_none() {
            let name = shown(project.as_deref());
            show(&format!(
                "{LISTEN}{name} is not running: its calls are refused until you start it"
            ));
        }
    }
    // The token is read, and a new one made, only once this listener runs: an expose whose listener is refused never
    // touches the token of the one that runs.
    let refused = match said.token(listener.bound(), words.new_token) {
        Ok(true) => None,
        Ok(false) => Some(format!("{LISTEN}{NO_TERMINAL}")),
        Err(error) => Some(format!("{LISTEN}cannot listen: {error}")),
    };
    if let Some(refused) = refused {
        listener.close().await;
        return Err(Stopped::Refused(refused));
    }
    let bound = listener.bound().join(", ");
    rows(host, env, &counted, "session_exposed", |count| {
        format!("{count} on {bound}")
    });
    let expiry = said.watch_expiry(around.warn_every);
    let code = {
        let typed = typed_lines(&around.input, &said, listener.bound());
        tokio::select! {
            code = ended(&end) => code,
            () = stopped(&mut heard) => 0,
            () = typed => 0,
        }
    };
    drop(expiry);
    listener.close().await;
    rows(host, env, &counted, "session_unexposed", |_| {
        format!("no longer exposed on {bound}")
    });
    Ok(code)
}

async fn ended(end: &End) -> i32 {
    let mut said = end.0.subscribe();
    // Its sender is held by `end`.
    let code = said.wait_for(Option::is_some).await.ok().and_then(|code| *code);
    code.unwrap_or(1)
}

// Until SIGINT, SIGTERM or SIGHUP.
async fn stopped(heard: &mut broadcast::Receiver<Signal>) {
    loop {
        match heard.recv().await {
            Ok(Signal::Interrupt | Signal::Terminate | Signal::HangUp) => return,
            Ok(Signal::Resize | Signal::Continue) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        }
    }
}

// The lines that the owner types in the terminal of the listener. It never returns: the end of the input ends nothing.
async fn typed_lines(input: &Input, said: &TerminalLines, bound: &[String]) {
    if input.is_tty()
        && let Ok(mut keys) = input.keys()
    {
        let mut line = Vec::new();
        let take = |line: &mut Vec<u8>| {
            said.typed(bound, &String::from_utf8_lossy(line));
            line.clear();
        };
        while let Ok(piece) = keys.next().await {
            let piece = piece.into_bytes();
            if piece.is_empty() {
                break;
            }
            for byte in piece {
                if byte == b'\n' || byte == b'\r' {
                    take(&mut line);
                } else {
                    line.push(byte);
                }
            }
        }
        if !line.is_empty() {
            take(&mut line);
        }
    }
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[tokio::test]
    async fn a_panic_that_nothing_catches_ends_it_with_1() {
        let end = End(watch::Sender::new(None));
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = said.clone();
        let complain: Hook = Arc::new(move |line: &str| into.lock().unwrap().push(line.to_owned()));
        let fine = guarded(async { Some(json!(1)) }, end.clone(), complain.clone()).await;
        assert_eq!((fine, *end.0.borrow()), (Some(json!(1)), None));
        let none = guarded(async { panic!("a value that is never printed") }, end.clone(), complain).await;
        assert_eq!((none, *end.0.borrow()), (None, Some(1)));
        assert_eq!(*said.lock().unwrap(), ["[listen] error: internal error"]);
    }

    #[test]
    fn no_project_is_served_with_a_credential_variable_of_any_inventory() {
        let base = format!("/tmp/ksc-envs-{}", std::process::id());
        std::fs::create_dir_all(format!("{base}/cfg/projects")).unwrap();
        let reviewers = |key: &str| json!({"r1": {"baseUrl": "https://review.example.com/v1", "model": "test-model", "keyEnv": key}});
        let write = |file: &str, key: &str| {
            std::fs::write(
                format!("{base}/{file}"),
                json!({"reviewers": reviewers(key)}).to_string(),
            )
            .unwrap();
        };
        write("cfg/inventory.json", "SHOP_REVIEW_KEY");
        write("cfg/projects/ops.json", "OPS_REVIEW_KEY");
        let mut env = Env::new();
        env.insert("KSPROXY_CONFIG_DIR".into(), format!("{base}/cfg"));
        env.insert("KSPROXY_STATE_DIR".into(), format!("{base}/st"));
        for name in ["SHOP_REVIEW_KEY", "OPS_REVIEW_KEY", "PLAIN_VARIABLE"] {
            env.insert(name.into(), "made-up".into());
        }
        let io = ksp_start::io::Io::own();
        let host = Host::new(Arc::new(ksp_kinds::all()), io);
        let own = targets::load_project(&host.kinds, None, &env);
        let own = own.unwrap_or_else(|_| panic!("the inventory loads"));
        let served = envs(&host, &env, &[None], &[&own]).unwrap();
        std::fs::remove_dir_all(&base).ok();
        let served = &served[&None];
        assert!(served.get("PLAIN_VARIABLE").is_some());
        assert!(served.get("SHOP_REVIEW_KEY").is_none() && served.get("OPS_REVIEW_KEY").is_none());
    }
}
