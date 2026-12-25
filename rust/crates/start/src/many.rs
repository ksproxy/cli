//! `startMany` of src/start-many.js: several projects in one `ksproxy start`. Each project runs the start of one project
//! with streams whose lines carry its name; this module checks everything before any of them opens, and stops them
//! together. With `--all-projects` a project that runs already is skipped and one with nothing to open is left out, and
//! the others go on; with a list both stop the start.

use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::task::{Context, Poll};

use ksp_agent::agent_md::{connect_command, connect_hint};
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::{Boxed, OwnerTerminal, Stop};
use ksp_base::trust::{CaFile, Trusted, apply_extra_cas};
use ksp_base::{Env, Object, js, paths};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::inventory_access::{Checker, check_access, check_named};
use ksp_inventory::projects::{every_credential, other_inventories};
use ksp_inventory::select::Item;
use ksp_secrets::vault_access::VaultAccess;
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, error::TryRecvError};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;

use crate::io::{Io, Stream};
use crate::live::{Rows, Which};
use crate::owner_ports::owner_forwards;
use crate::rule_tester::TestRouter;
use crate::screen_host::Connect;
use crate::signals::Signal;
use crate::start::{Host, StartOptions};
use crate::table::{ChosenName, Part, StartTable};
use crate::targets::{
    EVERY_RUNNING, Named, NotLoaded, Picker, choose_targets, chosen_names, load_project, name_of, not_running, picker,
    running_session, without_variables,
};

// The signals that stop, held until the sessions have taken them.
const SIGNALS_HELD: usize = 16;
pub(crate) const ANOTHER_STOPPED: &str = "another project stopped";
const OUTPUT_CLOSED: &str = "output closed";
const NOTHING_ANYWHERE: &str = "no project has anything to open";
// The key of the ports of the owner in the names of a start.
const PORTS: &str = "portforward";

pub struct Plan {
    /// None: the default project.
    pub projects: Vec<Option<String>>,
    /// `--all-projects`.
    pub every_project: bool,
    pub options: StartOptions,
}

/// What `start_many` gives the start of one of its projects, beside its `Host`. The start of a session checks no
/// permissions and trusts no CA: that is done. `host.rows` and `host.terminal` are those of all sessions, and `host.io`
/// the streams of this one, whose lines carry the project; a whole line of the log goes through `rows.text`, past that.
pub(crate) struct Session {
    /// `[shop] `, or empty with one project.
    pub label: String,
    pub several: bool,
    /// The signals, taken from before the session began: two receivers in place of the two of
    /// `host.signals.subscribe()`. A start takes them out. The first, at which the run stops, gets a signal from the
    /// relay of `start_many`, so that every session has it before any of them acts on it; the second gets it at once.
    pub signals: Option<[broadcast::Receiver<Signal>; 2]>,
    /// A close reason of `start_many` (`host.stop`).
    pub stop: watch::Receiver<Option<String>>,
    /// The session is ready (`host.ready`).
    pub ready: Arc<dyn Fn() + Send + Sync>,
    /// Turns true once every session is ready (`host.everyReady`).
    pub every_ready: Stop,
    pub extra_cas: Option<Trusted>,
    /// The chosen targets of every project.
    pub log_names: Vec<ChosenName>,
    pub table: Option<StartTable>,
    /// With `--view`.
    pub web: Option<SharedPage>,
    pub all_credentials: Vec<String>,
    /// None when the credential variables of every inventory cannot be named: the session says why.
    pub vault: Option<Arc<VaultAccess>>,
    /// The session began to end on its own; true when a target or a port of it is open.
    pub ended: Arc<dyn Fn(bool) + Send + Sync>,
    /// Before the CLOSING row of a session that ends on its own, with what `ended` is told: every other session counts
    /// as stopped from here on. True: there were others to stop, as `ended` will.
    pub ending: Arc<dyn Fn(bool) -> bool + Send + Sync>,
    /// The stop of the run of this session: `start_many` turns it true when it stops the session.
    pub halt: watch::Sender<bool>,
    /// The turns of the last lines of the sessions of this run.
    pub last_lines: Turns,
}

/// The order of the last lines. In Node they wait for the table, and go on in the order in which they began to wait.
/// Here each is a task of its own, and the threads that wake them have no order: each takes a turn when it begins to
/// wait, and says its lines once the turn before it is over. A turn waits only for earlier ones.
#[derive(Clone, Default)]
pub(crate) struct Turns(Arc<Mutex<Option<oneshot::Receiver<()>>>>);

/// One turn: it is over when this goes.
pub(crate) struct Turn {
    before: Option<oneshot::Receiver<()>>,
    _over: oneshot::Sender<()>,
}

impl Turns {
    pub(crate) fn take(&self) -> Turn {
        let (over, after) = oneshot::channel();
        Turn {
            before: lock(&self.0).replace(after),
            _over: over,
        }
    }
}

impl Turn {
    /// Ready once the turn before is over.
    pub(crate) async fn come(&mut self) {
        if let Some(before) = self.before.take() {
            // Nothing is sent: the sender goes with its turn.
            let _ = before.await;
        }
    }
}

/// The page that `start_many` opened.
#[derive(Clone)]
pub(crate) struct SharedPage {
    pub send: Arc<dyn Fn(Value) + Send + Sync>,
    pub router: TestRouter,
}

/// The open page: what it is sent. Its drop closes it.
pub(crate) trait PageSend: Send + Sync {
    fn send(&self, line: &Value);
}

impl PageSend for ksp_web::process::Page {
    fn send(&self, line: &Value) {
        ksp_web::process::Page::send(self, line);
    }
}

type SayLine = Arc<dyn Fn(&str) + Send + Sync>;
type OnAddress = Arc<dyn Fn(Option<&str>) + Send + Sync>;

/// What the opener of the page gets: the arguments of `openWebPage`.
pub(crate) struct PageAsk {
    pub env: Env,
    pub say: SayLine,
    pub stopped: Arc<dyn Fn() -> bool + Send + Sync>,
    pub on_line: Arc<dyn Fn(&Object) + Send + Sync>,
    pub on_address: OnAddress,
}

type OpenPage = Arc<dyn Fn(PageAsk) -> Boxed<'static, Option<Arc<dyn PageSend>>> + Send + Sync>;

/// The start of one project of the run.
type StartOne =
    Arc<dyn Fn(StartOptions, Env, Host, Option<Session>) -> Boxed<'static, Result<i32, String>> + Send + Sync>;

/// What a test replaces.
struct Hooks {
    start: StartOne,
    page: OpenPage,
    // None: the picker of the terminal, when standard input is one.
    picker: Option<Arc<dyn Picker>>,
}

impl Hooks {
    fn own() -> Hooks {
        Hooks {
            start: Arc::new(|options, env, host, session| {
                Box::pin(crate::start::start_in(options, env, host, session))
            }),
            picker: None,
            page: Arc::new(|ask: PageAsk| {
                Box::pin(async move {
                    let PageAsk {
                        env,
                        say,
                        stopped,
                        on_line,
                        on_address,
                    } = ask;
                    let page = crate::start::open_web_page(&env, say, stopped, None, on_line, on_address).await;
                    page.map(|page| page as Arc<dyn PageSend>)
                })
            }),
        }
    }
}

/// One output stream of a session (`LineStream`): each whole line goes to the real stream with the prefix in front, and a
/// line without its end waits for the rest.
struct LineStream {
    real: Arc<dyn Stream>,
    prefix: String,
    partial: Mutex<String>,
}

impl LineStream {
    fn new(real: Arc<dyn Stream>, prefix: String) -> LineStream {
        LineStream {
            real,
            prefix,
            partial: Mutex::default(),
        }
    }

    // The line still waiting for its end, written with an end, once the session is over.
    fn flush(&self) -> std::io::Result<()> {
        let mut partial = lock(&self.partial);
        if partial.is_empty() {
            return Ok(());
        }
        let rest = std::mem::take(&mut *partial);
        self.real.write(&format!("{}{rest}\n", self.prefix))
    }
}

impl Stream for LineStream {
    fn write(&self, text: &str) -> std::io::Result<()> {
        let mut partial = lock(&self.partial);
        partial.push_str(text);
        let Some(end) = partial.rfind('\n') else {
            return Ok(());
        };
        let rest = partial.split_off(end + 1);
        let whole = std::mem::replace(&mut *partial, rest);
        let lines: String = whole
            .split_inclusive('\n')
            .map(|line| format!("{}{line}", self.prefix))
            .collect();
        self.real.write(&lines)
    }
    fn is_tty(&self) -> bool {
        self.real.is_tty()
    }
    fn columns(&self) -> Option<u64> {
        self.real.columns()
    }
    fn rows(&self) -> Option<u64> {
        self.real.rows()
    }
    fn device(&self) -> Option<u64> {
        self.real.device()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The lines that `start_many` writes itself.
#[derive(Clone)]
struct Says {
    out: Arc<dyn Stream>,
    err: Arc<dyn Stream>,
    several: bool,
}

impl Says {
    fn label(&self, project: Option<&str>) -> String {
        match self.several {
            true => format!("[{}] ", name_of(project)),
            false => String::new(),
        }
    }

    // Before any session runs: a closed output changes nothing then.
    fn complain(&self, text: &str) {
        let _ = self.err.write(&format!("{text}\n"));
    }

    fn refuse(&self, text: &str) -> Result<i32, String> {
        self.complain(text);
        Ok(1)
    }
}

struct Entry {
    project: Option<String>,
    inventory: Inventory,
}

enum Refused {
    /// The line to print.
    Line(String),
    /// What Node throws.
    Thrown(String),
}

// Pre-check 1: every inventory loads.
fn load_projects(
    host: &Host,
    projects: &[Option<String>],
    env: &Env,
    label: &dyn Fn(Option<&str>) -> String,
) -> Result<Vec<Entry>, Refused> {
    let load = |project: &Option<String>| match load_project(&host.kinds, project.as_deref(), env) {
        Ok(inventory) => Ok(Entry {
            project: project.clone(),
            inventory,
        }),
        Err(NotLoaded::Inventory(error)) => Err(Refused::Line(format!("{}{error}", label(project.as_deref())))),
        Err(NotLoaded::Other(error)) => Err(Refused::Thrown(error)),
    };
    projects.iter().map(load).collect()
}

/// The projects that may start, and every inventory that was loaded.
struct Checked {
    entries: Vec<Entry>,
    left_out: Vec<Entry>,
}

// Pre-checks 1 and 2 of a list: every inventory loads, then no project has a live session.
fn check_projects(host: &Host, projects: &[Option<String>], env: &Env, says: &Says) -> Result<Checked, Refused> {
    let label = |project: Option<&str>| says.label(project);
    // In a list an inventory that does not load is said with no project.
    let entries = load_projects(host, projects, env, &|_| String::new())?;
    for project in projects {
        if let Some(live) = running_session(project.as_deref(), env) {
            let pid = live.get("pid").map(js::to_text).unwrap_or_default();
            return Err(Refused::Line(format!(
                "{}a session is already running (pid {pid}); stop it with Ctrl-C in its terminal",
                label(project.as_deref())
            )));
        }
    }
    Ok(Checked {
        entries,
        left_out: Vec::new(),
    })
}

fn left_out_line(says: &Says, project: Option<&str>) -> String {
    format!("{}nothing to open: left out", says.label(project))
}

// Pre-checks 2 and 1 with --all-projects: the projects that run are skipped first, so that their inventories are not
// loaded, then every inventory of the others loads, then a project with no target and no port of the owner is left out.
fn check_every_project(host: &Host, projects: &[Option<String>], env: &Env, says: &Says) -> Result<Checked, Refused> {
    let idle = not_running(projects, env, &mut |project, pid| {
        says.complain(&format!("{}already running (pid {pid}): skipped", says.label(project)));
    });
    if idle.is_empty() {
        return Err(Refused::Line(EVERY_RUNNING.into()));
    }
    let loaded = load_projects(host, &idle, env, &|project| says.label(project))?;
    let some = |entry: &Entry| {
        let of_entry = entry.inventory.kinds(&host.kinds);
        let mut kinds = of_entry.iter();
        let list = |key: &str| entry.inventory.targets().get(key).and_then(Value::as_array);
        kinds.any(|kind| list(kind.names().key).is_some_and(|list| !list.is_empty()))
            || !owner_forwards(&entry.inventory).is_empty()
    };
    let (entries, left_out): (Vec<Entry>, Vec<Entry>) = loaded.into_iter().partition(some);
    for entry in &left_out {
        says.complain(&left_out_line(says, entry.project.as_deref()));
    }
    if entries.is_empty() {
        return Err(Refused::Line(NOTHING_ANYWHERE.into()));
    }
    Ok(Checked { entries, left_out })
}

fn options_with(options: &StartOptions, named: Named) -> StartOptions {
    StartOptions {
        all: options.all,
        verbose: options.verbose,
        web: options.web,
        named,
        log_format: options.log_format.clone(),
    }
}

// The picker with the name of the project in its titles, which notes that it was cancelled.
struct OfProject<'a> {
    inner: &'a dyn Picker,
    label: String,
    cancelled: AtomicBool,
}

impl Picker for OfProject<'_> {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        Box::pin(async move {
            let title = format!("{}{title}", self.label);
            let answer = self.inner.pick(&title, items).await?;
            if answer.is_none() {
                self.cancelled.store(true, Ordering::SeqCst);
            }
            Ok(answer)
        })
    }
}

struct Chosen {
    project: Option<String>,
    options: StartOptions,
    names: Vec<ChosenName>,
}

// Pre-check 7: what each start gets. `--all`, kind flags or `--portforward` go to every start as given. Else the picker
// runs here, once per project, and the names picked go to the start of that project by kind key, which reaches a kind
// without a flag too, so no start runs a picker of its own.
async fn choose_all(
    host: &Host,
    checked: &Checked,
    options: &StartOptions,
    picker: Option<&dyn Picker>,
    every: bool,
    says: &Says,
) -> Result<Vec<Chosen>, String> {
    let entries = &checked.entries;
    let given = &options.named;
    let flagged = host.kinds.iter().any(|kind| given.kinds.contains_key(kind.names().key)) || given.ports.is_some();
    if options.all || flagged {
        let mut chosen = Vec::new();
        for entry in entries {
            let picked = choose_targets(&host.kinds, &entry.inventory, options.all, given, picker).await;
            // A name that the inventory does not have gives none here; the start of that project says so.
            let names = picked.map(|selection| chosen_names(entry.project.as_deref(), &selection));
            chosen.push(Chosen {
                project: entry.project.clone(),
                options: options_with(options, given.clone()),
                names: names.unwrap_or_default(),
            });
        }
        return Ok(chosen);
    }
    if (every || entries.len() > 1) && picker.is_none() {
        return Err("several projects need --all when not running in a terminal".into());
    }
    let mut chosen = Vec::new();
    for entry in entries {
        let project = entry.project.as_deref();
        let own = picker.map(|inner| OfProject {
            inner,
            label: says.label(project),
            cancelled: AtomicBool::new(false),
        });
        let asked = own.as_ref().map(|own| own as &dyn Picker);
        let selection = choose_targets(&host.kinds, &entry.inventory, false, given, asked).await?;
        let mut kinds: std::collections::BTreeMap<String, Vec<String>> = entry
            .inventory
            .kinds(&host.kinds)
            .iter()
            .map(|kind| (kind.names().key.to_owned(), Vec::new()))
            .collect();
        for (kind, target) in &selection.targets {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            kinds.entry(kind.names().key.into()).or_default().push(name.into());
        }
        let ports: Vec<String> = selection.ports.iter().map(|port| port.name.clone()).collect();
        if kinds.values().any(|list| !list.is_empty()) || !ports.is_empty() {
            let named = Named {
                kinds,
                ports: Some(ports),
            };
            chosen.push(Chosen {
                project: entry.project.clone(),
                options: options_with(options, named),
                names: chosen_names(project, &selection),
            });
        } else if !every || own.is_some_and(|own| own.cancelled.load(Ordering::SeqCst)) {
            return Err(format!("{}nothing selected", says.label(project)));
        } else {
            says.complain(&left_out_line(says, project));
        }
    }
    if chosen.is_empty() {
        return Err(NOTHING_ANYWHERE.into());
    }
    Ok(chosen)
}

#[derive(Default)]
struct Progress {
    failed: bool,
    ready: usize,
    // The projects whose start ended with nothing open.
    left_out: HashSet<Option<String>>,
}

/// What the sessions of a run share.
struct Running {
    says: Says,
    sessions: usize,
    // The signals of the process, read before each question whether a stop was asked.
    heard: Mutex<broadcast::Receiver<Signal>>,
    stopping: Arc<AtomicBool>,
    table: Option<StartTable>,
    stops: Vec<watch::Sender<Option<String>>>,
    // The stop of the run of each session.
    halts: Vec<watch::Sender<bool>>,
    progress: Mutex<Progress>,
    every_ready: watch::Sender<bool>,
    // Every session is ready, or one ended.
    settled: watch::Sender<bool>,
}

impl Running {
    // A signal is in this receiver before any session can act on it, so a session that stops at one is never taken for
    // one that ended on its own.
    fn stopping(&self) -> bool {
        let mut asked = false;
        let mut heard = lock(&self.heard);
        loop {
            match heard.try_recv() {
                Ok(Signal::Interrupt | Signal::Terminate | Signal::HangUp) => {
                    self.stopping.store(true, Ordering::SeqCst);
                    asked = true;
                }
                Ok(_) | Err(TryRecvError::Lagged(_)) => {}
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
        drop(heard);
        // As the handler of Node, which runs inside the write that the signal comes in: the table ends here, outside the
        // lock.
        if asked && let Some(table) = &self.table {
            table.close();
        }
        self.stopping.load(Ordering::SeqCst)
    }

    // Stops every session with one close reason; only the first call does anything. The table ends at once, without a
    // summary.
    fn stop_all(&self, reason: &str) {
        if self.stopping() || self.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(table) = &self.table {
            table.close();
        }
        self.halt(None);
        for stop in &self.stops {
            stop.send_replace(Some(reason.into()));
        }
    }

    // What `requestStop` of each session does at once: Node stops them in one piece, so nothing that one of them waits
    // for is taken before. Here their tasks hear of it later. Nobody is woken: each session does that for itself, after
    // the lines that come first.
    fn halt(&self, but: Option<usize>) {
        for (at, halt) in self.halts.iter().enumerate() {
            if Some(at) != but {
                halt.send_if_modified(|halted| {
                    *halted = true;
                    false
                });
            }
        }
    }

    // A session ends on its own when no stop was asked: the run fails, and every other session is stopped.
    fn ended_alone(&self) {
        if !self.stopping() {
            lock(&self.progress).failed = true;
        }
        self.stop_all(ANOTHER_STOPPED);
    }

    // A line while the sessions run. When it cannot be written every session stops.
    fn announce(&self, stream: &Arc<dyn Stream>, text: &str) {
        if stream.write(&format!("{text}\n")).is_err() {
            lock(&self.progress).failed = true;
            self.stop_all(OUTPUT_CLOSED);
        }
    }

    fn check_ready(&self) {
        let waited = {
            let progress = lock(&self.progress);
            progress.ready < self.sessions.saturating_sub(progress.left_out.len())
        };
        if !waited {
            self.every_ready.send_replace(true);
            self.settled.send_replace(true);
        }
    }
}

// Before the sessions Node has no handler of its own, so that a stop signal ends its process: the exit code that a shell
// gives such an end, of the first signal that `ends` takes. Pends while there is none.
async fn ended_by(heard: &mut broadcast::Receiver<Signal>, ends: impl Fn(Signal) -> bool + Send) -> i32 {
    loop {
        match heard.recv().await {
            Ok(signal) if ends(signal) => {
                if let Some(code) = code_of(signal) {
                    return code;
                }
            }
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return std::future::pending().await,
        }
    }
}

fn code_of(signal: Signal) -> Option<i32> {
    match signal {
        Signal::Interrupt => Some(128 + libc::SIGINT),
        Signal::Terminate => Some(128 + libc::SIGTERM),
        Signal::HangUp => Some(128 + libc::SIGHUP),
        Signal::Resize | Signal::Continue => None,
    }
}

/// The start of a session, polled in place. A panic of it gives None: it is caught as a rejection of the JavaScript is.
struct Caught(Boxed<'static, Result<i32, String>>);

impl Future for Caught {
    type Output = Option<Result<i32, String>>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        // Not polled again after a panic: this is ready then.
        match std::panic::catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(context))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(done)) => Poll::Ready(Some(done)),
            Err(_) => Poll::Ready(None),
        }
    }
}

/// The sessions of a run, all on the task of `start_many`, as Node has them on its one event loop: whenever one of them
/// can go on, each is polled in the order of the projects. So the screen gets the targets, and the table and the log their
/// rows, in that order, and a project comes later only when it has to wait. What they open runs side by side: each
/// waits for its programs and sockets without holding up the others. A task for each would run on threads of their own,
/// and whichever came first would be first.
struct Sessions {
    /// What a signal does to all sessions, as the one handler of Node: polled before them in every pass, and once more
    /// when the last one is over, so that a signal that ended them was also heard here. It never ends.
    relay: Boxed<'static, ()>,
    list: Vec<Option<Boxed<'static, i32>>>,
}

impl Sessions {
    /// The code of the next session that ends; None once none is left. A future that is dropped loses nothing.
    fn next(&mut self) -> impl Future<Output = Option<i32>> + '_ {
        std::future::poll_fn(|context| {
            let _ = self.relay.as_mut().poll(context);
            let mut left = false;
            for slot in &mut self.list {
                let Some(session) = slot else { continue };
                match session.as_mut().poll(context) {
                    Poll::Ready(code) => {
                        *slot = None;
                        return Poll::Ready(Some(code));
                    }
                    Poll::Pending => left = true,
                }
            }
            if left {
                return Poll::Pending;
            }
            let _ = self.relay.as_mut().poll(context);
            Poll::Ready(None)
        })
    }
}

// One session, from its start to what is said when it is over.
async fn session(
    start: Boxed<'static, Result<i32, String>>,
    run: Arc<Running>,
    project: Option<String>,
    part: Arc<Part>,
    table: Option<StartTable>,
    streams: [Arc<LineStream>; 2],
    page: Option<SharedPage>,
) -> i32 {
    let [out, err] = streams;
    let code = match Caught(start).await {
        Some(Ok(code)) => code,
        Some(Err(message)) => {
            let _ = err.write(&format!("ksproxy: {message}\n"));
            1
        }
        _ => 1,
    };
    let _ = out.flush();
    let _ = err.flush();
    if part.leaving() {
        run.announce(&run.says.err, &left_out_line(&run.says, project.as_deref()));
        // A signal that came in that line ends the table before the part of this project finishes it.
        run.stopping();
        if let Some(table) = &table {
            table.release();
        }
        lock(&run.progress).left_out.insert(project.clone());
        // The page was told that this project began: it is not running here any more.
        if let Some(page) = &page {
            (page.send)(json!({"ended": project}));
        }
        run.check_ready();
        return 0;
    }
    run.ended_alone();
    run.settled.send_replace(true);
    code
}

/// `env` names no project. The exit code, or what Node throws.
pub async fn start_many(plan: Plan, env: Env, host: Host) -> Result<i32, String> {
    run_many(plan, env, host, Hooks::own()).await
}

async fn run_many(plan: Plan, env: Env, host: Host, hooks: Hooks) -> Result<i32, String> {
    let Plan {
        projects,
        every_project: every,
        options,
    } = plan;
    // Every write to the terminal goes through the rows, which count what is on the screen.
    let rows = host
        .rows
        .clone()
        .unwrap_or_else(|| Rows::new(&host.io, &env, &host.signals, None));
    let io = Io {
        stdout: rows.stream(Which::Stdout),
        stderr: rows.stream(Which::Stderr),
    };
    // Before anything else, so that no signal is lost. Read before the sessions begin, and by the run after that.
    let mut heard = host.signals.subscribe();
    // A list of two or more, or --all-projects, also when one project is left: their lines then carry the project.
    let several = every || projects.len() > 1;
    let says = Says {
        out: io.stdout.clone(),
        err: io.stderr.clone(),
        several,
    };

    // Who can change the inventory files, before any is read: one bad file refuses the whole start.
    let named: Vec<Option<&str>> = projects.iter().map(Option::as_deref).collect();
    if let Some(lines) = check_access(&named, &env, &Checker::own())?.refusal {
        lines.iter().for_each(|line| says.complain(line));
        return Ok(1);
    }
    let checked = match every {
        true => check_every_project(&host, &projects, &env, &says),
        false => check_projects(&host, &projects, &env, &says),
    };
    let checked = match checked {
        Ok(checked) => checked,
        Err(Refused::Line(line)) => return says.refuse(&line),
        Err(Refused::Thrown(error)) => return Err(error),
    };
    let inventories: Vec<&Inventory> = checked.entries.iter().map(|entry| &entry.inventory).collect();
    if let Some(lines) = check_named(&inventories, &Checker::own()).refusal {
        lines.iter().for_each(|line| says.complain(line));
        return Ok(1);
    }
    // The extra CA files of every project and of --extra-ca-file are trusted once, by the whole process.
    let written = |entry: &Value| {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(CaFile {
            written: text("written")?,
            path: text("path")?,
        })
    };
    let files: Vec<CaFile> = inventories
        .iter()
        .filter_map(|inventory| inventory.targets().get("extraCaFiles")?.as_array())
        .flatten()
        .filter_map(written)
        .chain(host.extra_ca_files.iter().cloned())
        .collect();
    let trust = |line: &str| says.complain(&format!("[trust] {}", sanitize_for_terminal(line)));
    let extra_cas = match apply_extra_cas(&files, &env, &trust) {
        Ok(trusted) => trusted,
        Err(error) => return says.refuse(&error.message),
    };

    // The page of --view: opened once, here, before the picker; it is closed when this function ends. Every session tells
    // it its project, and the tests of the rule test that it asks go to the tester of their project.
    let stopping = Arc::new(AtomicBool::new(false));
    let (mut page, mut web) = (None, None);
    // When the page was told that start stops.
    let told_stop: Arc<std::sync::OnceLock<std::time::Instant>> = Arc::default();
    if options.web {
        let shown: Arc<OnceLock<Weak<dyn PageSend>>> = Arc::default();
        let to_page = shown.clone();
        let router = TestRouter::new(
            host.kinds.clone(),
            Arc::new(move |line: Value| {
                if let Some(page) = to_page.get().and_then(Weak::upgrade) {
                    page.send(&line);
                }
            }),
        );
        let tests = router.clone();
        let (says, stopped, screen) = (says.clone(), stopping.clone(), host.screen.clone());
        let ask = PageAsk {
            env: env.clone(),
            say: Arc::new(move |line: &str| says.complain(line)),
            stopped: Arc::new(move || stopped.load(Ordering::SeqCst)),
            // A test decides, which can take long.
            on_line: Arc::new(move |line: &Object| tokio::task::block_in_place(|| tests.on_line(line))),
            on_address: Arc::new(move |address: Option<&str>| {
                if let Some(screen) = &screen {
                    screen.connect(address.map_or(Connect::WebEnded, |at| Connect::Web(at.into())));
                }
            }),
        };
        page = tokio::select! {
            biased;
            code = ended_by(&mut heard, |_| true) => return Ok(code),
            page = (hooks.page)(ask) => page,
        };
        if let Some(page) = &page {
            let _ = shown.set(Arc::downgrade(page));
        }
        // Each session says that it stops; the page is told once.
        let (to_page, told) = (shown, told_stop.clone());
        let send = Arc::new(move |line: Value| {
            let stop = line.get("stopping") == Some(&Value::Bool(true));
            if stop && told.set(std::time::Instant::now()).is_err() {
                return;
            }
            if let Some(page) = to_page.get().and_then(Weak::upgrade) {
                page.send(&line);
            }
        });
        web = Some(SharedPage { send, router });
    }

    let picker = match hooks.picker.or_else(|| host.hooks.picker.clone()) {
        Some(given) => Some(given),
        None => host.input.is_tty().then(|| picker(&host.input, &io, &host.signals)),
    };
    // A SIGTERM or a SIGHUP cancels the picker, which takes it itself.
    let chosen = tokio::select! {
        biased;
        code = ended_by(&mut heard, |signal| signal == Signal::Interrupt) => return Ok(code),
        chosen = choose_all(&host, &checked, &options, picker.as_deref(), every, &says) => chosen,
    };
    let chosen = match chosen {
        Ok(chosen) => chosen,
        Err(line) => return says.refuse(&line),
    };
    let log_names: Vec<ChosenName> = chosen.iter().flat_map(|one| one.names.clone()).collect();
    let chosen_projects: Vec<Option<String>> = chosen.iter().map(|one| one.project.clone()).collect();
    // One table of the opening part for the whole run; none with --log-format.
    let table = options
        .log_format
        .is_none()
        .then(|| StartTable::new(&log_names, &chosen_projects, several));
    let loaded = checked.entries.iter().chain(&checked.left_out);
    // One terminal and one store for every project: one question at a time, and the passphrase of the store asked once.
    // A command and a keychain program get no credential variable of any valid inventory file.
    let all_credentials: Vec<String> = loaded
        .flat_map(|entry| entry.inventory.credential_variables(&host.kinds))
        .collect();
    let terminal: Arc<dyn OwnerTerminal> = host
        .terminal
        .clone()
        .unwrap_or_else(|| rows.guard(host.input.terminal_of_start(&io, host.signals.interrupt())));
    let every_named = other_inventories(&env).and_then(|others| every_credential(&env, &others, &host.kinds));
    let vault = match every_named {
        Ok(names) => {
            let bare = without_variables(&env, &[all_credentials.clone(), names].concat());
            Some(Arc::new(VaultAccess::new(bare, terminal.clone())?))
        }
        Err(_) => None,
    };

    // The receivers of the sessions and of the task of the signals, made before the last look: a signal that comes
    // after that look is in each of them, also one that comes before a session takes its first step.
    let mut asked = host.signals.subscribe();
    // What the relay below hands to the sessions.
    let (to_sessions, _) = broadcast::channel(SIGNALS_HELD);
    let receivers: Vec<[broadcast::Receiver<Signal>; 2]> = chosen
        .iter()
        .map(|_| [to_sessions.subscribe(), host.signals.subscribe()])
        .collect();
    // One that came between the steps above.
    while let Ok(signal) = heard.try_recv() {
        if let Some(code) = code_of(signal) {
            return Ok(code);
        }
    }

    let stops: Vec<watch::Sender<Option<String>>> = chosen.iter().map(|_| watch::Sender::new(None)).collect();
    let halts: Vec<watch::Sender<bool>> = chosen.iter().map(|_| watch::Sender::new(false)).collect();
    let run = Arc::new(Running {
        says: says.clone(),
        sessions: chosen.len(),
        heard: Mutex::new(heard),
        stopping,
        table: table.clone(),
        stops,
        halts,
        progress: Mutex::default(),
        every_ready: watch::Sender::new(false),
        settled: watch::Sender::new(false),
    });
    // As the handler of Node: a signal goes to every session, and then a question that is open ends. The open that this
    // frees finds the stop of its session.
    let relay = {
        let (terminal, run) = (terminal.clone(), Arc::downgrade(&run));
        async move {
            loop {
                match asked.recv().await {
                    // A window that changed its size is nothing to a session.
                    Ok(signal @ (Signal::Interrupt | Signal::Terminate | Signal::HangUp)) => {
                        if let Some(run) = run.upgrade() {
                            run.halt(None);
                        }
                        // None listens once every session is over.
                        let _ = to_sessions.send(signal);
                        terminal.stop();
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return std::future::pending().await,
                }
            }
        }
    };
    // Dropped with this future: the sessions and the task of the rows end then.
    let mut sessions = Sessions {
        relay: Box::pin(relay),
        list: Vec::new(),
    };
    let mut signals = JoinSet::new();
    let mut settled = run.settled.subscribe();
    let mut parts = Vec::new();
    let last_lines = Turns::default();
    // Before any session runs too: a write of one that fails is the error of the stream for all.
    let (mut broken, to_stop) = (rows.broken(), Arc::downgrade(&run));
    signals.spawn(async move {
        if broken.wait_for(|broken| *broken).await.is_ok()
            && let Some(run) = to_stop.upgrade()
        {
            lock(&run.progress).failed = true;
            run.stop_all(OUTPUT_CLOSED);
        }
    });
    for (at, ((one, stop), heard)) in chosen.into_iter().zip(&run.stops).zip(receivers).enumerate() {
        let project = one.project.clone();
        let label = says.label(project.as_deref());
        let line_stream = |real: &Arc<dyn Stream>| Arc::new(LineStream::new(real.clone(), label.clone()));
        let streams = [line_stream(&io.stdout), line_stream(&io.stderr)];
        // Its summary ends with a line end, which `announce` writes.
        let said = run.clone();
        let part = Part::new(Box::new(move |text| {
            said.announce(&said.says.err, text.strip_suffix('\n').unwrap_or(text));
        }));
        let ready = {
            let run = Arc::downgrade(&run);
            Arc::new(move || {
                if let Some(run) = run.upgrade() {
                    lock(&run.progress).ready += 1;
                    run.check_ready();
                }
            })
        };
        // Set once the others count as stopped for this session: they are owed the reason then.
        let halted_others = Arc::new(AtomicBool::new(false));
        let ending = {
            let (run, halted_others) = (Arc::downgrade(&run), halted_others.clone());
            Arc::new(move |any_open: bool| {
                // As `ended`: one that is left out stops nobody, and after a stop there is nobody left to stop.
                let Some(run) = run.upgrade() else {
                    return false;
                };
                if (every && !any_open) || run.stopping() {
                    return false;
                }
                halted_others.store(true, Ordering::SeqCst);
                run.halt(Some(at));
                true
            })
        };
        let ended = {
            let (run, part) = (Arc::downgrade(&run), part.clone());
            Arc::new(move |any_open: bool| {
                // After a stop no project is left out: it did not end on its own.
                // Nor one that the others already count as stopped for, whatever it has open now.
                let stops_nobody = every && !any_open && !halted_others.load(Ordering::SeqCst);
                if stops_nobody && !run.upgrade().is_some_and(|run| run.stopping()) {
                    // It stops nobody: it was never ready, and it is left out once it is over.
                    part.leave();
                } else if let Some(run) = run.upgrade() {
                    run.ended_alone();
                }
            })
        };
        let own_table = table.as_ref().map(|table| table.part(part.clone()));
        let given = Session {
            label,
            several,
            signals: Some(heard),
            stop: stop.subscribe(),
            ready,
            every_ready: run.every_ready.subscribe(),
            extra_cas: extra_cas.clone(),
            log_names: log_names.clone(),
            table: own_table.clone(),
            web: web.clone(),
            all_credentials: all_credentials.clone(),
            vault: vault.clone(),
            ended,
            ending,
            halt: run.halts[at].clone(),
            last_lines: last_lines.clone(),
        };
        let mut own = Host::new(
            host.kinds.clone(),
            Io {
                stdout: streams[0].clone(),
                stderr: streams[1].clone(),
            },
            host.input.clone(),
            host.signals.clone(),
        );
        own.screen = host.screen.clone();
        own.rows = Some(rows.clone());
        own.terminal = Some(terminal.clone());
        own.extra_ca_files = host.extra_ca_files.clone();
        // `...host` of Node: what a test replaced goes to every start.
        own.limits = host.limits.clone();
        own.hooks.picker = host.hooks.picker.clone();
        own.hooks.open_browser = host.hooks.open_browser.clone();
        own.hooks.fail_review = host.hooks.fail_review.clone();
        own.hooks.fail_calls = host.hooks.fail_calls.clone();
        own.hooks.control = host.hooks.control.clone();
        own.hooks.review_client = host.hooks.review_client.clone();
        let env_of = paths::with_project(&env, project.as_deref());
        let start = (hooks.start)(one.options, env_of, own, Some(given));
        let over = session(
            start,
            run.clone(),
            project.clone(),
            part,
            own_table,
            streams,
            web.clone(),
        );
        sessions.list.push(Some(Box::pin(over)));
        parts.push(project);
    }
    // The sessions run while this waits for them.
    let mut all_well = true;
    loop {
        tokio::select! {
            biased;
            _ = settled.wait_for(|settled| *settled) => break,
            Some(code) = sessions.next() => all_well &= code == 0,
        }
    }
    let opened: HashMap<(), usize> = {
        let progress = lock(&run.progress);
        [((), parts.iter().filter(|p| !progress.left_out.contains(*p)).count())].into()
    };
    let opened = opened.get(&()).copied().unwrap_or_default();
    // Once, after every project is open: the names in the one store, null while it is locked, never a question.
    if let (Some(page), Some(vault)) = (&page, &vault) {
        let names = vault.names_if_open().map(|names| {
            let one = |n: ksp_secrets::vault_access::Remembered| json!({"name": n.name, "since": n.since});
            names.into_iter().map(one).collect::<Vec<_>>()
        });
        page.send(&json!({"remembered": names}));
    }
    if opened == 0 {
        lock(&run.progress).failed = true;
        run.announce(&says.err, NOTHING_ANYWHERE);
    }
    // With several projects no project gives a hint of its own: the one hint for every project comes here.
    if !run.stopping() && several && opened > 0 {
        run.announce(&says.out, &connect_hint(None, true));
        if let Some(screen) = &host.screen {
            screen.connect(Connect::Local(connect_command(None, true)));
        }
    }
    // The screen of --interactive opens once every project is ready.
    if !run.stopping()
        && opened > 0
        && let Some(screen) = &host.screen
        && let Err(error) = screen.open()
    {
        lock(&run.progress).failed = true;
        run.stop_all(&format!("error: {error}"));
    }
    // The screen's own work can fail while the projects run: every project stops then, as at an open that fails.
    let mut screen_failed = host.screen.as_ref().map(|screen| screen.failed());
    loop {
        let failed = async {
            match &mut screen_failed {
                Some(failed) => failed.await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            words = failed => {
                screen_failed = None;
                lock(&run.progress).failed = true;
                run.stop_all(&format!("error: {words}"));
            }
            code = sessions.next() => match code {
                Some(code) => all_well &= code == 0,
                None => break,
            },
        }
    }
    let failed = lock(&run.progress).failed;
    // The page passes the word of the stop on before it goes.
    if let Some(told) = told_stop.get().copied().filter(|_| page.is_some()) {
        tokio::time::sleep(crate::start::left_of(told, std::time::Instant::now())).await;
    }
    Ok(i32::from(failed || !all_well))
}

#[cfg(test)]
#[path = "many_tests.rs"]
mod tests;
