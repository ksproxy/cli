//! src/portforward-cli.js: `ksproxy portforward`, the ports for yourself (the port forwards with a `localPort`),
//! opened without a start and without anything for an agent: no session file, no agent file, no tool, no call socket. It
//! runs in the foreground, each project in a temporary state folder of its own, so that it runs beside a start of the
//! same project and beside another portforward; what a killed one left, the next doctor, start or portforward cleans.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ksp_base::audit::{PORT_CLOSE_EVENT, PORT_OPEN_EVENT, append_audit, log_options_for};
use ksp_base::opening_line::{OPENING_MS, Opening};
use ksp_base::traits::{Askpass, Boxed, Kinds, OwnerTerminal, Store};
use ksp_base::{Env, Object, paths, started, time};
use ksp_inventory::doctor_folder::{FORWARDS_FOLDER, make_doctor_folder, reap_doctor_folders};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::inventory_access::{Checker, check_access, check_named};
use ksp_inventory::portforward::{FORWARD_KEY, hide_route};
use ksp_inventory::projects::{UsedPorts, every_credential, other_inventories, port_taken, used_ports};
use ksp_inventory::select::Item;
use ksp_kube::routes::{Cluster, ClusterOf};
use ksp_secrets::secret_file::PrivateFiles;
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_start::askpass::{AskpassRun, AskpassWanted, open_askpass};
use ksp_start::input::Input;
use ksp_start::open::health_every;
use ksp_start::owner_ports::{OwnerForward, OwnerPorts, PortsSetup, owner_forwards, port_busy};
use ksp_start::routes::{
    LoginLookup, Logins, RouteList, Routes, RoutesSetup, check_route_sockets, clusters_of, route_masters, routes_of,
};
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::table::{ChosenName, StartTable, shown_description};
use ksp_start::targets::{
    Named as Picked, NotLoaded, Picker, Selection, choose_targets, chosen_names, load_project, name_of, picker,
    without_variables,
};
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, Named, PrinterOptions};
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::cli::Host;
use crate::doctor::commands_of;
use crate::outer::{INTERRUPTED, caught, interrupted};

pub const NEEDS_TERMINAL: &str = "ksproxy portforward needs a terminal: run it in one";
pub const NAMES_OF_ONE: &str = "the names of port forwards belong to one project; use them with a single --project";
pub const ALL_OR_NAMES: &str = "give --all or the names of port forwards, not both";
/// The DOWN text of a port: there is no reconnect, so the way out is a new run.
pub const PORT_GONE: &str =
    "its route does not answer: if it stays down, end with Ctrl-C and run ksproxy portforward again";
pub const NOTHING_OPENED: &str = "nothing could be opened";
pub const NONE_HERE: &str = "nothing to open: no port forward has a localPort";
pub const NOTHING_ANYWHERE: &str = "no project has anything to open";
pub const LEAVE_RUNNING: &str = "Leave this running. Ctrl-C closes every port.";

// The lines of a port that are rows of the table while it runs, as in start.
const TABLE_EVENTS: [&str; 4] = ["target_opening", "target_up", "target_skipped", "target_warn"];

/// The refusal of an option of start.
pub fn not_here(flag: &str) -> String {
    format!(
        "{flag} is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards"
    )
}

/// The SKIPPED text of a port that something holds already, such as a start of the same project.
pub fn port_in_use(port: u16) -> String {
    format!("port {port} could not be opened: EADDRINUSE")
}

/// The arguments after the projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortforwardArgs {
    pub all: bool,
    pub names: Vec<String>,
}

/// `count` is the number of projects, `usize::MAX` with --all-projects: names go with one project only. A word that
/// does not start with a dash is a name.
pub fn parse_portforward_args(args: &[String], kinds: &Kinds, count: usize) -> Result<PortforwardArgs, String> {
    let mut parsed = PortforwardArgs {
        all: false,
        names: Vec::new(),
    };
    let mut refused: Vec<String> = kinds
        .flagged()
        .filter_map(|kind| kind.names().flag)
        .map(|flag| format!("--{flag}"))
        .collect();
    refused.push(format!("--{FORWARD_KEY}"));
    refused.extend(["-v", "--verbose", "--extra-ca-file", "--log-format", "--view"].map(str::to_owned));
    for arg in args {
        if arg == "--all" {
            parsed.all = true;
        } else if !arg.starts_with('-') {
            parsed.names.push(arg.clone());
        } else {
            let flag = arg.split('=').next().unwrap_or_default();
            return Err(if refused.iter().any(|one| one == flag) {
                not_here(flag)
            } else {
                format!("unknown option for portforward: {arg}")
            });
        }
    }
    if parsed.all && !parsed.names.is_empty() {
        return Err(ALL_OR_NAMES.to_owned());
    }
    if count > 1 && !parsed.names.is_empty() {
        return Err(NAMES_OF_ONE.to_owned());
    }
    Ok(parsed)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// What ends the run: the first reason stays. It ends the table and a question of the terminal too.
struct Stopper {
    stop: watch::Sender<bool>,
    reason: Mutex<Option<String>>,
    table: Mutex<Option<StartTable>>,
    terminal: Arc<dyn OwnerTerminal>,
}

impl Stopper {
    fn fire(&self, why: &str) {
        {
            let mut reason = lock(&self.reason);
            if reason.is_some() {
                return;
            }
            *reason = Some(why.to_owned());
        }
        self.stop.send_replace(true);
        if let Some(table) = &*lock(&self.table) {
            table.close();
        }
        self.terminal.stop();
    }

    fn stopping(&self) -> bool {
        *self.stop.borrow()
    }
}

// The task that hears the signals of the run. **Drop:** it ends.
struct Hears(tokio::task::JoinHandle<()>);

impl Hears {
    fn new(mut signals: broadcast::Receiver<Signal>, stopper: Arc<Stopper>) -> Hears {
        Hears(tokio::spawn(async move {
            while let Ok(signal) = signals.recv().await {
                match signal {
                    Signal::Interrupt => stopper.fire("Ctrl-C"),
                    Signal::Terminate => stopper.fire("terminated"),
                    Signal::HangUp => stopper.fire("terminal closed"),
                    Signal::Resize | Signal::Continue => {}
                }
            }
        }))
    }
}

impl Drop for Hears {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// The two streams and the lines of the ports.
struct Out {
    stdout: Arc<dyn ksp_start::io::Stream>,
    stderr: Arc<dyn ksp_start::io::Stream>,
    env: Env,
    alive: [AtomicBool; 2],
    stopper: Arc<Stopper>,
    printers: Mutex<HashMap<Option<String>, LogPrinter>>,
    several: bool,
}

impl Out {
    // False once a stream is closed, such as a pipe to head: the run stops.
    fn write(&self, error: bool, text: &str) {
        let stream = if error { &self.stderr } else { &self.stdout };
        let alive = &self.alive[usize::from(error)];
        if alive.load(Ordering::SeqCst) && stream.write(text).is_err() {
            alive.store(false, Ordering::SeqCst);
            self.stopper.fire("output closed");
        }
    }

    fn say(&self, text: &str) {
        self.write(true, &format!("{text}\n"));
    }

    fn shape(&self) -> (usize, bool) {
        let look = log_options_for(self.stderr.is_tty(), self.stderr.columns(), &self.env);
        (usize::try_from(look.width).unwrap_or(usize::MAX), look.color)
    }

    fn line(&self, printer: &LogPrinter, entry: &Object) -> Option<String> {
        let (width, color) = self.shape();
        let how = LineOptions {
            width: Some(width as u64),
            color,
            name: None,
            show_id: false,
        };
        printer.line(entry, how)
    }

    // A line of a port: a row of the table while it runs, else a log line of its project.
    fn show(&self, project: Option<&str>, entry: Object) {
        let mut full = Object::new();
        full.insert("ts".into(), time::iso_string(time::now_ms()).into());
        full.extend(entry);
        let table = lock(&self.stopper.table).clone();
        let event = full.get("event").and_then(Value::as_str).unwrap_or_default();
        let (width, color) = self.shape();
        let line = match table {
            Some(table) if table.running() && TABLE_EVENTS.contains(&event) => {
                Some(table.row(&full, project, Some(width), color))
            }
            _ => lock(&self.printers)
                .get(&project.map(str::to_owned))
                .and_then(|printer| self.line(printer, &full)),
        };
        if let Some(line) = line {
            self.say(&line);
        }
    }
}

// The temporary state folder of a project, removed with all that is in it.
struct Folder(String);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

// The access log of a project: an entry when a port first opens, and one for each such port when the run ends.
struct AccessLog {
    env: Env,
    pid: i32,
    // In the order they opened.
    opened: Mutex<Vec<String>>,
}

impl AccessLog {
    // The log is best effort.
    fn write(&self, event: &str, port: &str) {
        let written = || -> Result<(), String> {
            paths::ensure_dir(&paths::log_dir(&self.env)?)?;
            let mut entry = Object::new();
            entry.insert("event".into(), event.into());
            entry.insert("port".into(), port.into());
            entry.insert("pid".into(), self.pid.into());
            append_audit(&paths::audit_log_path(&self.env)?, &entry)
        };
        written().ok();
    }
}

// The ports of one project.
struct ProjectRun {
    name: Option<String>,
    routes: RouteList,
    masters: Arc<Routes>,
    owners: OwnerPorts,
    helper: tokio::sync::Mutex<Option<AskpassRun>>,
    askpass: Arc<Mutex<Option<Arc<dyn Askpass>>>>,
    private: Arc<PrivateFiles>,
    log: Arc<AccessLog>,
    selection: Selection,
    env: Env,
    session: String,
    // Last: the folder goes when everything that stands in it has ended.
    folder: Mutex<Option<Folder>>,
}

impl ProjectRun {
    async fn close(&self) {
        let Some(folder) = lock(&self.folder).take() else {
            return;
        };
        self.owners.close_all().await;
        self.masters.close_all().await;
        if let Some(helper) = self.helper.lock().await.take() {
            helper.close().await;
        }
        self.private.close();
        for port in std::mem::take(&mut *lock(&self.log.opened)) {
            self.log.write(PORT_CLOSE_EVENT, &port);
        }
        drop(folder);
    }
}

// What the runs of all projects are made with.
struct Making<'a> {
    host: &'a Host,
    env: &'a Env,
    pid: i32,
    out: Arc<Out>,
    stopper: Arc<Stopper>,
    vault: Arc<dyn Store>,
    several: bool,
}

struct Chosen {
    project: Option<String>,
    inventory: Arc<Inventory>,
    forwards: Vec<OwnerForward>,
}

impl Making<'_> {
    fn label(&self, project: Option<&str>) -> String {
        label(self.several, project)
    }

    // The ports of one project, in a temporary state folder of its own. Each cluster is open for the port forwards
    // only. A port of another project, and one that something answers on already, is SKIPPED before its route opens.
    // Every program gets the environment without the credential variables of any inventory file. A saved password is
    // the variable, the command of the inventory or the store, never a question: this command asks for no secret.
    fn run_of(&self, chosen: Chosen) -> Result<ProjectRun, String> {
        let kinds = &self.host.kinds;
        let Chosen {
            project,
            inventory,
            forwards,
        } = chosen;
        let own = paths::with_project(self.env, project.as_deref());
        let inventories = other_inventories(&own)?;
        let ports = used_ports(&own, &inventories, kinds)?;
        let bare = without_variables(&own, &every_credential(&own, &inventories, kinds)?);
        let folder = Folder(make_doctor_folder(self.env, self.pid, FORWARDS_FOLDER)?);
        let open_env = bare.with_state_folder(&folder.0);
        let session = paths::session_dir(&open_env)?;
        paths::ensure_dir(&paths::socket_dir(&open_env)?)?;
        paths::ensure_dir(&session)?;
        let selection = Selection {
            targets: Vec::new(),
            ports: forwards.clone(),
        };
        let routes = routes_of(kinds, &inventory, &selection);
        let mut sources = Sources::new(self.vault.clone(), self.stopper.terminal.clone(), bare.clone());
        sources.held = inventory
            .credential_variables(kinds)
            .into_iter()
            .filter_map(|variable| {
                let value = own.get(&variable)?.clone();
                Some((variable, value))
            })
            .collect();
        sources.commands = commands_of(&inventory);
        sources.refs = inventory.references().to_vec();
        sources.stop = Some(self.stopper.stop.subscribe());
        let label = self.label(project.as_deref());
        let out = self.out.clone();
        let say: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |text: &str| out.say(&format!("{label}{text}")));
        sources.say = Some({
            let say = say.clone();
            Arc::new(move |text: &str| say(text))
        });
        let sources = Arc::new(SecretSources::new(sources));
        let private = Arc::new(PrivateFiles::new(&session, bare.clone()).map_err(|error| error.to_string())?);
        let askpass: Arc<Mutex<Option<Arc<dyn Askpass>>>> = Arc::default();
        let lookup: LoginLookup = Arc::new(move |wanted: &str, about: &str| -> Boxed<'static, _> {
            let sources = sources.clone();
            let (wanted, about) = (wanted.to_owned(), about.to_owned());
            Box::pin(async move { sources.lookup(&wanted, &about).await })
        });
        let logins = {
            let (askpass, stopper) = (askpass.clone(), self.stopper.clone());
            Logins {
                lookup: Some(lookup),
                remember: None,
                private_files: Some(private.clone()),
                askpass: Arc::new(move || lock(&askpass).clone()),
                say: Arc::new(move |text: &str, _: &str| say(text)),
                stopped: Arc::new(move || stopper.stopping()),
            }
        };
        let cluster = cluster_of(&inventory, ports.clone_ports());
        let masters = Arc::new(route_masters(RoutesSetup {
            env: open_env.clone(),
            session_dir: session.clone(),
            logins: Some(Arc::new(logins)),
            routes: routes.clone(),
            cluster,
            stop: Some(self.stopper.stop.subscribe()),
            own_tunnel: true,
            start_ms: None,
        }));
        let log = Arc::new(AccessLog {
            env: own,
            pid: self.pid,
            opened: Mutex::default(),
        });
        let lifecycle = {
            let (log, out, project) = (log.clone(), self.out.clone(), project.clone());
            Arc::new(move |entry: Object| {
                let event = entry.get("event").and_then(Value::as_str).unwrap_or_default();
                if event == "target_up" {
                    let port = entry.get("target").and_then(Value::as_str).unwrap_or_default();
                    let mut opened = lock(&log.opened);
                    if !opened.iter().any(|one| one == port) {
                        opened.push(port.to_owned());
                        log.write(PORT_OPEN_EVENT, port);
                    }
                }
                if event != "target_opening" {
                    out.show(project.as_deref(), entry);
                }
            })
        };
        let shown = {
            let (out, project) = (self.out.clone(), project.clone());
            Arc::new(move |entry: Value| {
                if let Value::Object(entry) = entry {
                    out.show(project.as_deref(), entry);
                }
            })
        };
        let owners = OwnerPorts::new(
            forwards,
            PortsSetup {
                masters: masters.clone(),
                lifecycle,
                record: Arc::new(|_| {}),
                changed: Arc::new(|| {}),
                opening: Some(Opening {
                    show: shown,
                    ms: Some(OPENING_MS),
                    exclusive: None,
                }),
                stop: self.stopper.stop.subscribe(),
                taken: Arc::new(move |port, _| {
                    let named = port_taken(Some(i64::from(port)), &ports);
                    Box::pin(async move {
                        match named {
                            Some(problem) => Some(problem),
                            None => port_busy(port).await.then(|| port_in_use(port)),
                        }
                    })
                }),
                gone: Some(PORT_GONE.to_owned()),
            },
        );
        Ok(ProjectRun {
            name: project,
            routes,
            masters,
            owners,
            helper: tokio::sync::Mutex::new(None),
            askpass,
            private,
            log,
            selection,
            env: open_env,
            session,
            folder: Mutex::new(Some(folder)),
        })
    }
}

fn label(several: bool, project: Option<&str>) -> String {
    if several {
        format!("[{}] ", name_of(project))
    } else {
        String::new()
    }
}

// The port of the tunnel of a new cluster is one that no other project names.
fn cluster_of(inventory: &Arc<Inventory>, ports: UsedPorts) -> ClusterOf {
    let inventory = inventory.clone();
    Arc::new(move |name: &str, _| {
        let target = inventory.forward_cluster(name).cloned().unwrap_or_default();
        let port = target
            .get("tunnel")
            .and_then(|tunnel| tunnel.get("localPort"))
            .and_then(Value::as_i64);
        let problem = port_taken(port, &ports);
        Cluster {
            target,
            open: true,
            own: true,
            problem,
        }
    })
}

trait ClonePorts {
    fn clone_ports(&self) -> UsedPorts;
}

impl ClonePorts for UsedPorts {
    fn clone_ports(&self) -> UsedPorts {
        UsedPorts {
            used: self.used.clone(),
            unreadable: self.unreadable.clone(),
            reason: self.reason.clone(),
        }
    }
}

// The ports of one project to open; None when the picker was left. `names` as start --portforward takes them; with
// neither names nor --all the picker asks, with only the ports for yourself.
async fn choose_ports(
    kinds: &Kinds,
    inventory: &Inventory,
    args: &PortforwardArgs,
    pick: &dyn Picker,
    label: &str,
) -> Result<Option<Vec<OwnerForward>>, String> {
    if !args.names.is_empty() {
        let named = Picked {
            kinds: Default::default(),
            ports: Some(args.names.clone()),
        };
        return Ok(Some(
            choose_targets(kinds, inventory, false, &named, Some(pick)).await?.ports,
        ));
    }
    let owners = owner_forwards(inventory);
    if args.all || owners.is_empty() {
        return Ok(Some(owners));
    }
    let items: Vec<Item> = owners
        .iter()
        .map(|forward| Item {
            label: forward.name.clone(),
            hint: Some(shown_description(Some(&forward.description))),
        })
        .collect();
    let answer = pick.pick(&format!("{label}Which ports for yourself?"), &items).await?;
    Ok(answer.map(|picked| picked.iter().filter_map(|at| owners.get(*at).cloned()).collect()))
}

/// Runs the command for the projects; `every_project` with `--all-projects`. `env` is the root environment, without a
/// project. 0 after Ctrl-C, SIGTERM or SIGHUP, else 1. Before anything else standard input must be a terminal, also
/// with names or --all: a hurdle for a program that runs it, never a wall.
pub(crate) async fn portforward(
    host: &Host,
    projects: &[Option<String>],
    every_project: bool,
    args: &PortforwardArgs,
    env: &Env,
) -> Result<i32, String> {
    if !host.input_tty.unwrap_or_else(|| Input::own().is_tty()) {
        host.err(NEEDS_TERMINAL);
        return Ok(1);
    }
    let several = every_project || projects.len() > 1;
    // Who can change the inventory files, before anything is read, asked or opened.
    let asked: Vec<Option<&str>> = projects.iter().map(Option::as_deref).collect();
    if let Some(refusal) = check_access(&asked, env, &Checker::own())?.refusal {
        for line in &refusal {
            host.err(line);
        }
        return Ok(1);
    }
    let mut entries = Vec::new();
    for project in projects {
        match load_project(&host.kinds, project.as_deref(), env) {
            Ok(inventory) => entries.push((project.clone(), Arc::new(inventory))),
            Err(NotLoaded::Inventory(error)) => {
                host.err(&format!("{}{error}", label(several, project.as_deref())));
                return Ok(1);
            }
            Err(NotLoaded::Other(error)) => return Err(error),
        }
    }
    let inventories: Vec<&Inventory> = entries.iter().map(|(_, inventory)| &**inventory).collect();
    if let Some(refusal) = check_named(&inventories, &Checker::own()).refusal {
        for line in &refusal {
            host.err(line);
        }
        return Ok(1);
    }
    let signals = match &host.signals {
        Some(signals) => signals.clone(),
        None => ProcessSignals::listen().map_err(|error| error.to_string())?,
    };
    let pick = match &host.picker {
        Some(pick) => pick.clone(),
        None => picker(&Input::own(), &host.io, &signals),
    };
    // Until the ports open, a SIGINT ends the command, as it ends Node, which has no handler for it yet.
    let mut interrupted = interrupted(Some(&signals))?;
    // A project with no port to open: with --all-projects it is left out, else that ends the command.
    let mut chosen = Vec::new();
    for (project, inventory) in entries {
        let label = label(several, project.as_deref());
        let chosen_ports = tokio::select! {
            biased;
            got = choose_ports(&host.kinds, &inventory, args, &*pick, &label) => got,
            () = &mut interrupted => return Ok(INTERRUPTED),
        };
        let got = match chosen_ports {
            Ok(got) => got,
            Err(error) => {
                host.err(&error);
                return Ok(1);
            }
        };
        let cancelled = got.is_none();
        let forwards = got.unwrap_or_default();
        if forwards.is_empty() {
            if every_project && !cancelled {
                host.err(&format!("{label}nothing to open: left out"));
                continue;
            }
            let why = if owner_forwards(&inventory).is_empty() {
                NONE_HERE
            } else {
                "nothing selected"
            };
            host.err(&format!("{label}{why}"));
            return Ok(1);
        }
        chosen.push(Chosen {
            project,
            inventory,
            forwards,
        });
    }
    let Some(first) = chosen.first() else {
        host.err(NOTHING_ANYWHERE);
        return Ok(1);
    };
    let first = first.project.clone();

    // One terminal for the run: no secret is asked here, only the passphrase of the store and the other questions of an
    // ssh that logs in with a saved password.
    let terminal = host.terminal_or_own(signals.interrupt());
    let stopper = Arc::new(Stopper {
        stop: watch::Sender::new(false),
        reason: Mutex::default(),
        table: Mutex::default(),
        terminal,
    });
    let _hears = Hears::new(signals.subscribe(), stopper.clone());
    let names: Vec<ChosenName> = chosen
        .iter()
        .flat_map(|one| {
            let selection = Selection {
                targets: Vec::new(),
                ports: one.forwards.clone(),
            };
            chosen_names(one.project.as_deref(), &selection)
        })
        .collect();
    let named = || {
        names.iter().map(|name| Named::Target {
            project: name.project.as_deref(),
            target: &name.target,
        })
    };
    let printer = |project: Option<&str>, several: bool| {
        let mut printer = LogPrinter::new(
            &host.kinds,
            PrinterOptions {
                format: Format::Default,
                project,
                several,
                // portforward has no -v: its DOWN and UP lines keep their text, which is the only place that says why.
                verbose: true,
                max_name: usize::MAX,
                rule_text: None,
            },
        );
        printer.set_names(named());
        printer
    };
    let out = Arc::new(Out {
        stdout: host.io.stdout.clone(),
        stderr: host.io.stderr.clone(),
        env: env.clone(),
        alive: [AtomicBool::new(true), AtomicBool::new(true)],
        stopper: stopper.clone(),
        printers: Mutex::new(
            chosen
                .iter()
                .map(|one| (one.project.clone(), printer(one.project.as_deref(), several)))
                .collect(),
        ),
        several,
    });
    let pid = i32::try_from(std::process::id()).unwrap_or(i32::MAX);
    // What a killed run left is closed with the environment without the credential variables of any inventory file.
    let own = paths::with_project(env, first.as_deref());
    let reap_env = without_variables(env, &host.every_credential(&own)?);
    for line in started::end_leftovers(&reap_env, pid, None).await {
        out.say(&line);
    }
    for line in reap_doctor_folders(&reap_env, pid, &host.kinds).await? {
        out.say(&line);
    }
    // The store, read only, by the environment without any credential variable, as for the reap.
    let vault: Arc<dyn Store> = match &host.read_store {
        Some(store) => store.clone(),
        None => Arc::new(host.vault_without(&reap_env, &[], stopper.terminal.clone())?),
    };
    let table = StartTable::new(
        &names,
        &chosen.iter().map(|one| one.project.clone()).collect::<Vec<_>>(),
        out.several,
    );
    *lock(&stopper.table) = Some(table.clone());
    let making = Making {
        host,
        env,
        pid,
        out: out.clone(),
        stopper: stopper.clone(),
        vault,
        several,
    };
    let mut runs = Vec::new();
    let last = printer(None, false);
    let ran = caught(run_all(&making, chosen, &mut runs, &table, &last)).await;
    // After a panic the run ends as at a stop, with 1.
    let ended = match ran {
        Some(ended) => ended,
        None => {
            stopper.fire("error: internal error");
            end_run(&making, &runs, &last).await;
            Ok(1)
        }
    };
    table.close();
    for run in &runs {
        run.close().await;
    }
    *lock(&stopper.table) = None;
    ended
}

// From the first route to the end of the run; the caller closes what `runs` holds, also after an error.
async fn run_all(
    making: &Making<'_>,
    chosen: Vec<Chosen>,
    runs: &mut Vec<ProjectRun>,
    table: &StartTable,
    last: &LogPrinter,
) -> Result<i32, String> {
    let (out, stopper) = (&making.out, &making.stopper);
    for one in chosen {
        let label = making.label(one.project.as_deref());
        let clusters_from = one.inventory.clone();
        let run = making.run_of(one)?;
        runs.push(run);
        let Some(run) = runs.last() else {
            continue;
        };
        if let Err(error) = check_route_sockets(&run.routes, &run.masters) {
            out.say(&format!("{label}{error}"));
            return Ok(1);
        }
        // The helper of the saved ssh passwords, only when a route or the tunnel of a cluster of this run has one.
        let wanted = AskpassWanted {
            env: &run.env,
            session_dir: &run.session,
            terminal: stopper.terminal.clone(),
            selection: &run.selection,
            routes: &run.routes,
            clusters: &clusters_of(&clusters_from, &run.routes),
        };
        match open_askpass(wanted).await {
            Ok(helper) => {
                *lock(&run.askpass) = helper.as_ref().map(AskpassRun::askpass);
                *run.helper.lock().await = helper;
            }
            Err(error) => {
                out.say(&format!("{label}the ssh helper could not start: {error}"));
                return Ok(1);
            }
        }
    }
    let (width, _) = out.shape();
    if let Some(header) = table.header(Some(width)) {
        out.say(&header);
    }
    let stopping = {
        let stopper = stopper.clone();
        move || stopper.stopping()
    };
    for run in runs.iter() {
        if stopper.stopping() {
            break;
        }
        run.owners.open_all(&stopping).await;
    }
    if !stopper.stopping() {
        // The project that finishes last writes the summary: every project finishes at once.
        let write = |text: &str| out.write(true, text);
        let finished: Vec<_> = runs
            .iter()
            .map(|run| table.finish(run.name.as_deref(), &write))
            .collect();
        for one in finished {
            one.await;
        }
        if runs.iter().all(|run| run.owners.count() == 0) {
            out.say(NOTHING_OPENED);
            return Ok(1);
        }
        out.write(false, &format!("{LEAVE_RUNNING}\n"));
        // The health rounds, one after the other: a port whose route stops answering is DOWN, and UP once it answers
        // again.
        let every = health_every(making.env);
        let mut stopped = stopper.stop.subscribe();
        loop {
            tokio::select! {
                biased;
                _ = stopped.wait_for(|stopped| *stopped) => break,
                () = tokio::time::sleep(every) => {}
            }
            let rounds = async {
                for run in runs.iter() {
                    run.owners.check().await;
                }
            };
            tokio::select! {
                biased;
                _ = stopped.wait_for(|stopped| *stopped) => break,
                () = rounds => {}
            }
        }
    }
    end_run(making, runs, last).await;
    Ok(0)
}

// Says why the run ends, closes every port and says how many there were.
async fn end_run(making: &Making<'_>, runs: &[ProjectRun], last: &LogPrinter) {
    let (out, stopper) = (&making.out, &making.stopper);
    // The lines of the end belong to the whole run, not to one project.
    let end = |event: &str, message: String| {
        let mut entry = Object::new();
        entry.insert("ts".into(), time::iso_string(time::now_ms()).into());
        entry.insert("event".into(), event.into());
        entry.insert("message".into(), message.into());
        if let Some(line) = out.line(last, &entry) {
            out.say(&line);
        }
    };
    let reason = lock(&stopper.reason).clone().unwrap_or_default();
    end("session_closing", hide_route(&reason));
    let mut count = 0;
    for run in runs.iter() {
        count += run.owners.count();
    }
    for run in runs.iter() {
        run.close().await;
    }
    let ports = if count == 1 { "port" } else { "ports" };
    end("session_end", format!("{count} {ports} closed"));
}
