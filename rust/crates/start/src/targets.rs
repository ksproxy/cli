//! The selection of targets and ports (`chooseTargets`, `chosenNames` of src/start.js) and what src/start-many.js has
//! that `doctor` and `expose` take too.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;

use ksp_base::paths::{self, PROJECT_DEFAULT};
use ksp_base::traits::{Boxed, Kind, Kinds, cli_name};
use ksp_base::{Env, Object, session};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_inventory::select::{Item, Screen, line_checkbox, raw_checkbox};
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::input::Input;
use crate::io::{Io, Stream};
use crate::owner_ports::{OWNER_LABEL, OwnerForward, owner_forwards, without_local_port};
use crate::signals::{ProcessSignals, Signal};
use crate::table::{ChosenName, shown_description};

// The key of the ports of the owner, as the flag of its names (`FORWARD_KEY` of src/portforward.js).
const FORWARD_KEY: &str = "portforward";

/// The names given for each kind, by kind key, and for the ports of the owner.
#[derive(Debug, Clone, Default)]
pub struct Named {
    pub kinds: BTreeMap<String, Vec<String>>,
    pub ports: Option<Vec<String>>,
}

/// What a run opens: the targets in the order of the kinds and then of the selection, and the ports of the owner.
#[derive(Clone, Default)]
pub struct Selection {
    pub targets: Vec<(Arc<dyn Kind>, Object)>,
    pub ports: Vec<OwnerForward>,
}

/// The picker of the targets (`pick`).
pub trait Picker: Send + Sync {
    /// None: cancelled.
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>>;
}

/// The picker on the terminal of this process: `checkbox` of src/select.js on the one reader.
pub fn picker(input: &Input, io: &Io, signals: &ProcessSignals) -> Arc<dyn Picker> {
    Arc::new(OfInput {
        input: input.clone(),
        screen: io.stderr.clone(),
        signals: signals.clone(),
    })
}

struct OfInput {
    input: Input,
    screen: Arc<dyn Stream>,
    signals: ProcessSignals,
}

impl Picker for OfInput {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        Box::pin(async move {
            let mut chunks = self.input.chunks();
            let mut output = Written(self.screen.clone());
            if !self.input.is_tty() {
                return line_checkbox(title, items, &mut chunks, &mut output).await;
            }
            // Before the picker begins, so that a signal at its first moment is heard.
            let mut heard = self.signals.subscribe();
            let (send, stop) = watch::channel(false);
            let screen = OnTerminal {
                input: &self.input,
                screen: &*self.screen,
            };
            tokio::select! {
                biased;
                got = raw_checkbox(title, items, &mut chunks, &mut output, &screen, stop) => got,
                () = hung_up(&mut heard, &send) => Ok(None),
            }
        })
    }
}

// Sets the stop at a SIGTERM or a SIGHUP, which cancel the picker, and then waits for ever.
async fn hung_up(heard: &mut broadcast::Receiver<Signal>, stop: &watch::Sender<bool>) {
    loop {
        match heard.recv().await {
            Ok(Signal::Terminate | Signal::HangUp) => break,
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    stop.send_replace(true);
    std::future::pending().await
}

// The screen of the picker: a stream that takes its text whole.
struct Written(Arc<dyn Stream>);

impl io::Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The picker writes whole texts, so no character is cut here.
        self.0.write(&String::from_utf8_lossy(bytes))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct OnTerminal<'a> {
    input: &'a Input,
    screen: &'a dyn Stream,
}

impl Screen for OnTerminal<'_> {
    fn columns(&self) -> Option<usize> {
        self.screen.columns().and_then(|columns| usize::try_from(columns).ok())
    }

    fn raw(&self) -> io::Result<Box<dyn std::any::Any + Send>> {
        self.input.raw()
    }
}

// The names of one section of the inventory that are given, in the order of the inventory.
fn pick_by_name<T: Clone>(
    label: &str,
    names: &[String],
    list: &[T],
    name_of: impl Fn(&T) -> &str,
) -> Result<Vec<T>, String> {
    let known = |name: &str| list.iter().any(|one| name_of(one) == name);
    if let Some(unknown) = names.iter().find(|name| !known(name)) {
        let all: Vec<&str> = list.iter().map(&name_of).collect();
        let all = if all.is_empty() {
            "none".to_owned()
        } else {
            all.join(", ")
        };
        return Err(format!(
            "unknown {label} target \"{unknown}\"; known {label} targets: {all}"
        ));
    }
    Ok(list
        .iter()
        .filter(|one| names.iter().any(|name| name == name_of(one)))
        .cloned()
        .collect())
}

fn text_of<'a>(target: &'a Object, key: &str) -> &'a str {
    target.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn targets_of(inventory: &Inventory, key: &str) -> Vec<Object> {
    let list = inventory.targets().get(key).and_then(Value::as_array);
    let entries = list.into_iter().flatten();
    entries.filter_map(|entry| entry.as_object().cloned()).collect()
}

/// `chooseTargets`. `picker` None: standard input is no terminal. The error is the line to print.
pub async fn choose_targets(
    kinds: &Kinds,
    inventory: &Inventory,
    all: bool,
    named: &Named,
    picker: Option<&dyn Picker>,
) -> Result<Selection, String> {
    let owners = owner_forwards(inventory);
    // `kinds` are those of ksproxy; the inventory adds its own.
    let kinds = &inventory.kinds(kinds);
    let shared = |kind: &dyn Kind| kinds.shared(kind.names().key);
    let mut selection = Selection::default();
    if all {
        for kind in kinds.iter() {
            let targets = targets_of(inventory, kind.names().key);
            selection
                .targets
                .extend(targets.into_iter().filter_map(|target| Some((shared(kind)?, target))));
        }
        selection.ports = owners;
        return Ok(selection);
    }

    if kinds.iter().any(|kind| named.kinds.contains_key(kind.names().key)) || named.ports.is_some() {
        for kind in kinds.iter() {
            let key = kind.names().key;
            let given = named.kinds.get(key).map(Vec::as_slice).unwrap_or_default();
            let targets = targets_of(inventory, key);
            let picked = pick_by_name(cli_name(kind), given, &targets, |target| text_of(target, "name"))?;
            selection
                .targets
                .extend(picked.into_iter().filter_map(|target| Some((shared(kind)?, target))));
        }
        let names = named.ports.as_deref().unwrap_or_default();
        if let Some(plain) = without_local_port(inventory, names) {
            return Err(plain);
        }
        selection.ports = pick_by_name(FORWARD_KEY, names, &owners, |port| &port.name)?;
        return Ok(selection);
    }

    let Some(picker) = picker else {
        // The flag of every kind that is not brokered, and of each brokered kind the inventory holds a target of; a
        // kind without a flag is named by none; then --portforward when the inventory has a port of the owner.
        let mut flags: Vec<String> = kinds
            .flagged()
            .filter(|kind| !kind.brokered() || !targets_of(inventory, kind.names().key).is_empty())
            .filter_map(|kind| kind.names().flag)
            .map(|flag| format!("--{flag}"))
            .collect();
        if !owners.is_empty() {
            flags.push(format!("--{FORWARD_KEY}"));
        }
        return Err(format!(
            "no targets selected: use {} or --all when not running in a terminal",
            flags.join(", ")
        ));
    };

    // One group per kind that has targets, and one for the ports of the owner, last, when the inventory has one:
    // never the address of a port, only its name and description.
    enum Group {
        Kind(Arc<dyn Kind>, Vec<Object>),
        Ports(Vec<OwnerForward>),
    }
    let mut groups: Vec<Group> = kinds
        .iter()
        .filter_map(|kind| {
            let targets = targets_of(inventory, kind.names().key);
            (!targets.is_empty()).then(|| shared(kind).map(|kind| Group::Kind(kind, targets)))?
        })
        .collect();
    if !owners.is_empty() {
        groups.push(Group::Ports(owners));
    }
    let chosen: Vec<usize> = if groups.len() > 1 {
        let items: Vec<Item> = groups
            .iter()
            .map(|group| match group {
                Group::Kind(kind, list) => {
                    let names = kind.names();
                    Item {
                        label: names.key.to_owned(),
                        hint: Some(format!("{} {}", list.len(), names.count_noun)),
                    }
                }
                Group::Ports(list) => Item {
                    label: FORWARD_KEY.to_owned(),
                    hint: Some(format!("{} port(s)", list.len())),
                },
            })
            .collect();
        match picker.pick("Which kinds of proxy?", &items).await? {
            Some(chosen) => chosen,
            None => return Ok(Selection::default()),
        }
    } else {
        (0..groups.len()).collect()
    };

    for at in chosen {
        let Some(group) = groups.get(at) else {
            continue;
        };
        // Beside the name only the description, as the table shows it: never a host, port, user or database.
        let item = |name: &str, description: Option<&str>| Item {
            label: name.to_owned(),
            hint: Some(shown_description(description)),
        };
        let (title, items): (String, Vec<Item>) = match group {
            Group::Kind(kind, list) => (
                format!("Which {} targets?", kind.names().key),
                list.iter()
                    .map(|t| item(text_of(t, "name"), t.get("description").and_then(Value::as_str)))
                    .collect(),
            ),
            Group::Ports(list) => (
                "Which ports for yourself?".to_owned(),
                list.iter().map(|f| item(&f.name, Some(&f.description))).collect(),
            ),
        };
        let Some(picked) = picker.pick(&title, &items).await? else {
            return Ok(Selection::default());
        };
        match group {
            Group::Kind(kind, list) => {
                let picked = picked.iter().filter_map(|at| list.get(*at));
                selection
                    .targets
                    .extend(picked.map(|target| (kind.clone(), target.clone())));
            }
            Group::Ports(list) => {
                selection.ports = picked.iter().filter_map(|at| list.get(*at).cloned()).collect();
            }
        }
    }
    Ok(selection)
}

/// `chosenNames`.
pub fn chosen_names(project: Option<&str>, selection: &Selection) -> Vec<ChosenName> {
    let chosen = |kind: &str, name: &str, description: Option<&str>| ChosenName {
        project: project.map(str::to_owned),
        target: name.to_owned(),
        kind: kind.to_owned(),
        description: description.map(str::to_owned),
    };
    let targets = selection.targets.iter().map(|(kind, target)| {
        let description = target.get("description").and_then(Value::as_str);
        chosen(kind.names().label, text_of(target, "name"), description)
    });
    let ports = selection
        .ports
        .iter()
        .map(|port| chosen(OWNER_LABEL, &port.name, Some(&port.description)));
    targets.chain(ports).collect()
}

/// Why `load_project` gave no inventory.
pub enum NotLoaded {
    /// An error of the inventory: its text is printed as it is.
    Inventory(String),
    /// What Node throws, such as a project name that breaks the rule.
    Other(String),
}

/// `loadProject`.
pub fn load_project(kinds: &Kinds, project: Option<&str>, env: &Env) -> Result<Inventory, NotLoaded> {
    let own = paths::with_project(env, project);
    let file = paths::inventory_path(&own).map_err(NotLoaded::Other)?;
    let hint = paths::init_command(&own).map_err(NotLoaded::Other)?;
    load_inventory(&file, &hint, kinds).map_err(|error| NotLoaded::Inventory(error.0))
}

/// `runningSession`: the live session of the project.
pub fn running_session(project: Option<&str>, env: &Env) -> Option<Value> {
    let dir = paths::session_dir(&paths::with_project(env, project)).ok()?;
    session::live_session(&dir, session::is_live)
}

/// `notRunning`: the projects without a live session; `on_running` gets each other one with the pid of its session.
pub fn not_running(
    projects: &[Option<String>],
    env: &Env,
    on_running: &mut dyn FnMut(Option<&str>, i64),
) -> Vec<Option<String>> {
    let mut idle = |project: &Option<String>| {
        let Some(live) = running_session(project.as_deref(), env) else {
            return true;
        };
        let pid = live.get("pid").and_then(session::pid_of).unwrap_or_default();
        on_running(project.as_deref(), i64::from(pid));
        false
    };
    projects.iter().filter(|project| idle(project)).cloned().collect()
}

/// `servedEnvs`: what `expose` serves each project with, without the credential variables of every listed project.
pub fn served_envs(
    kinds: &Kinds,
    projects: &[Option<String>],
    inventories: &[&Inventory],
    env: &Env,
) -> HashMap<Option<String>, Env> {
    let credentials: Vec<String> = inventories
        .iter()
        .flat_map(|inventory| inventory.credential_variables(&inventory.kinds(kinds)))
        .collect();
    let bare = without_variables(env, &credentials);
    projects
        .iter()
        .map(|project| (project.clone(), paths::with_project(&bare, project.as_deref())))
        .collect()
}

/// `nameOf`: `default` for None.
pub fn name_of(project: Option<&str>) -> &str {
    project.unwrap_or(PROJECT_DEFAULT)
}

/// `withoutVariables`.
pub fn without_variables(env: &Env, names: &[String]) -> Env {
    let mut out = env.clone();
    for name in names {
        out.remove(name);
    }
    out
}

/// `EVERY_RUNNING` of src/start-many.js.
pub const EVERY_RUNNING: &str = "every project is already running";
