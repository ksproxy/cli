//! src/doctor.js: `ksproxy doctor`. The pre-checks of start, each one reported, then every target that start would open
//! with the same arguments, opened as start opens it, checked by the doctor hook of its kind, and closed again, one
//! after another. It writes no session file, no agent file, no call socket and no audit entry: the targets open with a
//! temporary state folder inside the root state folder, removed when the project is done, also after a stop.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use ksp_agent::tools::hold_tunnel;
use ksp_base::audit::log_options_for;
use ksp_base::http::hide::hide_secrets;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::refs::is_plain_user;
use ksp_base::text::clip;
use ksp_base::traits::{
    Askpass, Boxed, CheckCtx, Checkup, Kind, LoginCtx, OwnerTerminal, Say, SecretFiles as _, Store,
};
use ksp_base::trust::{CaFile, Trusted, apply_extra_cas, write_bundle};
use ksp_base::{Env, Object, js, paths, started, time};
use ksp_inventory::doctor_folder::{DOCTOR_FOLDER, make_doctor_folder, reap_doctor_folders};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::inventory_access::{Checker, check_access, check_named, refusal_text};
use ksp_inventory::portforward::{FORWARD_KEY, hide_route};
use ksp_inventory::projects::{
    UsedPorts, every_credential, every_secret_file, other_inventories, port_taken, used_ports,
};
use ksp_kube::routes::{Cluster, ClusterOf};
use ksp_secrets::secret_file::{PrivateFiles, left_secret_files};
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_start::askpass::{AskpassWanted, open_askpass};
use ksp_start::open::{
    Lookup, OpenRequest, OpenResult, Prepared, TargetContext, TunnelWanted, open_target, prepare_targets,
};
use ksp_start::owner_ports::{OWNER_LABEL, OwnerForward};
use ksp_start::routes::{
    LoginLookup, Logins, RouteList, Routes, RoutesSetup, check_route_sockets, clusters_of, open_first_servers,
    route_masters, routes_of,
};
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::{
    EVERY_RUNNING, Named as Picked, NotLoaded, Selection, choose_targets, chosen_names, load_project, name_of,
    not_running, running_session, without_variables,
};
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, Named, PrinterOptions, Said};
use serde_json::Value;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

use crate::cli::Host;
use crate::cli::args::StartArgs;
use crate::outer::caught;

const CHECK: Duration = Duration::from_secs(30);
const DETAIL_MAX: usize = 200;
// A line is not clipped to the width of the terminal: a reason that start gives can be long, and is shown whole.
const NO_CLIP: u64 = (1 << 53) - 1;
// The name of the check of the permissions of the inventory files: the one of a project's inventory.
const PERMISSIONS: &str = "inventory";
const LEFT_PRIVATE: &str =
    "private files of an earlier ksproxy start are left in its session folder; the next ksproxy start removes them";

/// The times of `doctor` that a test lowers.
#[derive(Clone)]
pub struct DoctorLimits {
    pub check: Duration,
    /// The close limit of each kind by its name.
    pub close: BTreeMap<String, Duration>,
    pub tunnel_close: Option<Duration>,
    pub tunnel_step: Option<Duration>,
}

impl Default for DoctorLimits {
    fn default() -> DoctorLimits {
        DoctorLimits {
            check: CHECK,
            close: BTreeMap::new(),
            tunnel_close: None,
            tunnel_step: None,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// Why the run stops; the first reason stays.
struct Stopper {
    stop: watch::Sender<bool>,
    reason: Mutex<Option<String>>,
}

impl Stopper {
    fn fire(&self, why: &str) {
        lock(&self.reason).get_or_insert_with(|| why.to_owned());
        self.stop.send_replace(true);
    }
}

fn why(signal: &Signal) -> Option<&'static str> {
    match signal {
        Signal::Interrupt => Some("Ctrl-C"),
        Signal::Terminate => Some("terminated"),
        Signal::HangUp => Some("terminal closed"),
        Signal::Resize | Signal::Continue => None,
    }
}

// The signals of the run, heard by a task so that they end a wait; `stopping` also looks at once.
struct Stop {
    stopper: Arc<Stopper>,
    heard: Mutex<broadcast::Receiver<Signal>>,
    task: JoinHandle<()>,
}

impl Stop {
    fn new(signals: &ProcessSignals) -> Stop {
        let stopper = Arc::new(Stopper {
            stop: watch::Sender::new(false),
            reason: Mutex::default(),
        });
        let mut all = signals.subscribe();
        let fired = stopper.clone();
        let task = tokio::spawn(async move {
            while let Ok(signal) = all.recv().await {
                if let Some(why) = why(&signal) {
                    fired.fire(why);
                }
            }
        });
        Stop {
            stopper,
            heard: Mutex::new(signals.subscribe()),
            task,
        }
    }

    fn stopping(&self) -> bool {
        let mut heard = lock(&self.heard);
        while let Ok(signal) = heard.try_recv() {
            if let Some(why) = why(&signal) {
                self.stopper.fire(why);
            }
        }
        *self.stopper.stop.borrow()
    }

    fn receiver(&self) -> watch::Receiver<bool> {
        self.stopper.stop.subscribe()
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// The values that no line of a project shows. A value that a later lookup finds is hidden from then on.
type Held = Arc<Mutex<Vec<String>>>;

// The lines of the run.
struct Lines {
    stdout: Arc<dyn ksp_start::io::Stream>,
    env: Env,
    // One printer per project, as start makes them, and one for the lines of the whole run.
    projects: Mutex<HashMap<Option<String>, LogPrinter>>,
    run: Mutex<LogPrinter>,
    stop: Arc<Stopper>,
    // False once the output is closed, such as a pipe to head.
    alive: AtomicBool,
    failed: AtomicUsize,
    several: bool,
}

// Who a line is of: the whole run, or a project.
#[derive(Clone, Copy)]
enum Who<'a> {
    Run,
    Project(Option<&'a str>),
}

impl Lines {
    fn write(&self, text: &str) {
        if self.alive.load(Ordering::SeqCst) && self.stdout.write(text).is_err() {
            self.alive.store(false, Ordering::SeqCst);
            self.stop.fire("output closed");
        }
    }

    // The name of a check: the check alone for the whole run and for one project; with several projects a check of a
    // project is the project, a space and the check, which keeps it apart from a target of the same name.
    fn check_name(&self, who: Who<'_>, check: &str) -> String {
        match who {
            Who::Project(project) if self.several => format!("{} {check}", name_of(project)),
            _ => check.to_owned(),
        }
    }

    fn with_printer<T>(&self, who: Who<'_>, work: impl FnOnce(&LogPrinter) -> T) -> Option<T> {
        match who {
            Who::Run => Some(work(&lock(&self.run))),
            Who::Project(project) => lock(&self.projects).get(&project.map(str::to_owned)).map(work),
        }
    }

    // One line in the format of the log, with every value of `hide` in its message replaced by [hidden].
    fn show(&self, who: Who<'_>, mut entry: Object, hide: &[String], check: Option<&str>) {
        let message = entry.get("message").map_or_else(|| "undefined".into(), js::to_text);
        entry.insert("message".into(), hide_secrets(&message, hide, true).into());
        let mut all = Object::new();
        all.insert("ts".into(), time::iso_string(time::now_ms()).into());
        all.extend(entry);
        let look = log_options_for(self.stdout.is_tty(), self.stdout.columns(), &self.env);
        let name = check.map(|check| self.check_name(who, check));
        let how = LineOptions {
            width: Some(NO_CLIP),
            color: look.color,
            name: name.as_deref(),
            show_id: false,
        };
        if let Some(Some(line)) = self.with_printer(who, |printer| printer.line(&all, how)) {
            self.write(&format!("{line}\n"));
        }
    }

    // A line that a target or a login says.
    fn said(&self, project: Option<&str>, kind: &str, target: &str, text: &str, hide: &[String]) {
        let ts = time::iso_string(time::now_ms());
        let text = hide_secrets(text, hide, true);
        let said = Said {
            ts: &ts,
            kind,
            target,
            text: &text,
        };
        if let Some(line) = self.with_printer(Who::Project(project), |printer| printer.said(said, None, false)) {
            self.write(&format!("{line}\n"));
        }
    }

    fn warn(&self, who: Who<'_>, message: &str, check: &str) {
        self.show(who, entry("target_warn", None, None, message), &[], Some(check));
    }

    fn report(&self, who: Who<'_>, ok: bool, mut said: Object, hide: &[String], check: Option<&str>) {
        if !ok {
            self.failed.fetch_add(1, Ordering::SeqCst);
        }
        let event = if ok { "doctor_ok" } else { "doctor_fail" };
        let mut all = Object::new();
        all.insert("event".into(), event.into());
        said.shift_remove("event");
        all.extend(said);
        self.show(who, all, hide, check);
    }

    fn precheck(&self, who: Who<'_>, check: &str, problem: Option<String>, fine: &str) {
        let ok = problem.is_none();
        let message = problem.unwrap_or_else(|| fine.to_owned());
        self.report(who, ok, message_entry(&message), &[], Some(check));
    }

    fn fail(&self, project: Option<&str>, check: &str, message: &str, hide: &[String]) {
        self.report(Who::Project(project), false, message_entry(message), hide, Some(check));
    }
}

fn message_entry(message: &str) -> Object {
    let mut entry = Object::new();
    entry.insert("message".into(), message.into());
    entry
}

fn entry(event: &str, kind: Option<&str>, target: Option<&str>, message: &str) -> Object {
    let mut entry = Object::new();
    entry.insert("event".into(), event.into());
    if let Some(kind) = kind {
        entry.insert("kind".into(), kind.into());
    }
    if let Some(target) = target {
        entry.insert("target".into(), target.into());
    }
    entry.insert("message".into(), message.into());
    entry
}

// The check of a kind that panics gives no answer of its own, as one that throws.
struct Caught<'a>(Pin<Box<dyn Future<Output = Checkup> + Send + 'a>>);

impl Future for Caught<'_> {
    type Output = Option<Checkup>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        match catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(context))) {
            Ok(Poll::Ready(checkup)) => Poll::Ready(Some(checkup)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(None),
        }
    }
}

fn name_in(target: &Object) -> &str {
    target.get("name").and_then(Value::as_str).unwrap_or_default()
}

// The selection of one project as start makes it from the options, without the picker: the names of the kind flags, by
// kind, and each plain name added to the kind that holds the target of that name; with neither a kind flag nor a name
// every target is chosen, and every port forward with a new server or cluster.
async fn selection_of(host: &Host, inventory: &Inventory, args: &StartArgs) -> Result<Selection, String> {
    let kinds = &inventory.kinds(&host.kinds);
    let targets = |key: &str| {
        let targets = inventory.targets().get(key).and_then(Value::as_array);
        targets.into_iter().flatten().filter_map(Value::as_object)
    };
    let mut named: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (flag, names) in &args.named {
        if let Some(kind) = kinds.by_flag(flag) {
            named.insert(kind.names().key.to_owned(), names.clone());
        }
    }
    for name in &args.names {
        let of: Vec<&str> = kinds
            .iter()
            .map(|kind| kind.names().key)
            .filter(|key| targets(key).any(|target| name_in(target) == name))
            .collect();
        if of.is_empty() {
            let mut known: Vec<&str> = Vec::new();
            for target in kinds.iter().flat_map(|kind| targets(kind.names().key)) {
                if !known.contains(&name_in(target)) {
                    known.push(name_in(target));
                }
            }
            let known = if known.is_empty() {
                "none".into()
            } else {
                known.join(", ")
            };
            return Err(format!("unknown target \"{name}\"; known targets: {known}"));
        }
        for key in of {
            named.entry(key.to_owned()).or_default().push(name.clone());
        }
    }
    let some = !named.is_empty();
    let picked = Picked {
        kinds: named,
        ports: None,
    };
    let mut chosen = choose_targets(&host.kinds, inventory, args.all || !some, &picked, None).await?;
    // No port of the owner is opened: only the new server or cluster of a port forward is tested. One that goes through
    // a target is tested with that target.
    let new = inventory.forwards().iter().filter(|forward| forward.target.is_none());
    chosen.ports = new
        .filter(|_| !some)
        .filter_map(|forward| {
            let route = inventory.route(FORWARD_KEY, &forward.name)?.clone();
            Some(OwnerForward {
                name: forward.name.clone(),
                description: forward.description.clone(),
                local_port: forward.local_port,
                route,
            })
        })
        .collect();
    Ok(chosen)
}

// The forms of a target's secrets that its kind hides, as start finds the short ones: none when it panics.
fn forms_of(kind: &dyn Kind, target: &Object, secrets: &Env) -> Vec<String> {
    catch_unwind(AssertUnwindSafe(|| kind.hidden_forms(target, secrets))).unwrap_or_default()
}

struct Run<'a> {
    host: &'a Host,
    env: &'a Env,
    lines: Arc<Lines>,
    stop: Stop,
    terminal: Arc<dyn OwnerTerminal>,
    flag_cas: Vec<String>,
    pid: i32,
    ok: usize,
    total: usize,
    forwards_ok: usize,
    forwards: usize,
}

// What every target of one project is opened with.
struct Project<'a> {
    name: Option<&'a str>,
    held: Held,
    lookup: Arc<SecretSources>,
    ports: UsedPorts,
    env: Env,
    session: String,
    private: Arc<PrivateFiles>,
    files: Vec<String>,
    files_problem: Option<String>,
    bundle: Option<String>,
    store: Arc<dyn Store>,
    askpass: Option<Arc<dyn Askpass>>,
    // The same, for the logins of the first servers, which are made before the helper.
    asked: Arc<Mutex<Option<Arc<dyn Askpass>>>>,
}

// The temporary state folder of a project, removed with all that is in it.
struct Folder(String);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

impl Run<'_> {
    // The doctor hook of an opened target, within its limit and until a stop, which gives None.
    async fn check(&self, kind: &dyn Kind, context: CheckCtx<'_>) -> Option<(bool, String)> {
        let limit = context.time_limit;
        let (abort, aborted) = watch::channel(false);
        let checked = Caught(kind.doctor(CheckCtx {
            stop: aborted,
            ..context
        }));
        let mut stop = self.stop.receiver();
        let got = tokio::select! {
            biased;
            _ = stop.wait_for(|stopped| *stopped) => None,
            checked = checked => Some(match checked {
                Some(checkup) => (checkup.ok, checkup.detail),
                None => (false, "the check failed".to_owned()),
            }),
            () = tokio::time::sleep(limit) => Some((
                false,
                format!("the check did not finish within {} seconds", js::number_text(limit.as_secs_f64())),
            )),
        };
        abort.send_replace(true);
        got
    }

    // One target: opened as start opens it, with start's WARN and SKIPPED lines, then its check, OK or FAIL, then
    // closed. Every credential of the project, the target's own secrets and their hidden forms are hidden in each line.
    async fn target(
        &mut self,
        project: &Project<'_>,
        inventory: &Inventory,
        kind: Arc<dyn Kind>,
        target: &Object,
        tunnel: Option<TunnelWanted>,
        prepared: Option<Value>,
    ) {
        let key = kind.names().key;
        let label = kind.names().label;
        let name = name_in(target).to_owned();
        // Until the secrets are read, the values of the project as they grow.
        let own: Arc<Mutex<Option<Vec<String>>>> = Arc::default();
        let held = project.held.clone();
        let hide = {
            let own = own.clone();
            move || lock(&own).clone().unwrap_or_else(|| lock(&held).clone())
        };
        let lifecycle = |said: Object| {
            let event = said.get("event").and_then(Value::as_str);
            if matches!(event, Some("target_warn" | "target_skipped")) {
                self.lines.show(Who::Project(project.name), said, &hide(), None);
            }
        };
        let say: Say = {
            let (lines, hide) = (self.lines.clone(), hide.clone());
            let (project, name) = (project.name.map(str::to_owned), name.clone());
            Arc::new(move |text: &str, _| lines.said(project.as_deref(), label, &name, text, &hide()))
        };
        // The secrets are hidden from the moment they are read, before the tunnel's trial.
        let on_secrets = |secrets: &Env| {
            let mut all = lock(&project.held).clone();
            let values = secrets.iter().filter(|(name, _)| !is_plain_user(name));
            all.extend(values.map(|(_, value)| value.clone()));
            all.extend(forms_of(&*kind, target, secrets));
            *lock(&own) = Some(all);
        };
        let lookup: Lookup = {
            let (sources, held) = (project.lookup.clone(), project.held.clone());
            let about = name.clone();
            Arc::new(move |wanted: &str| {
                let (sources, held) = (sources.clone(), held.clone());
                let (wanted, about) = (wanted.to_owned(), about.clone());
                Box::pin(async move { keep(held, sources.lookup(&wanted, &about).await) })
            })
        };
        let mut context = TargetContext::new(project.env.clone(), project.session.clone(), self.stop.receiver(), say);
        context.private_files = Some(project.private.clone());
        context.secret_files.clone_from(&project.files);
        context.secret_files.extend(self.flag_cas.iter().cloned());
        context.secret_files_problem.clone_from(&project.files_problem);
        context.extra_ca_bundle.clone_from(&project.bundle);
        context.prepared = prepared;
        // A kind may leave to its check what open would run, as the command kind its ping.
        context.checking = true;
        // A kind that logs in through the browser gets the store and the terminal of the run, and no browser: doctor
        // uses a remembered login, renews it, and never makes a new one.
        context.login = Some(LoginCtx {
            label: None,
            project: paths::project_of(&paths::with_project(self.env, project.name))
                .ok()
                .flatten()
                .map(str::to_owned),
            browser: false,
            terminal: self.terminal.clone(),
            open_browser: None,
            show_address: None,
            store: project.store.clone(),
        });
        context.askpass.clone_from(&project.askpass);
        context.close_limits.clone_from(&self.host.doctor_limits.close);
        context.tunnel_close = self.host.doctor_limits.tunnel_close;
        let mut request = OpenRequest::new(
            kind.clone(),
            target,
            context,
            lookup,
            &project.ports,
            &lifecycle,
            self.stop.receiver(),
        );
        request.on_secrets = Some(&on_secrets);
        request.tunnel = tunnel;
        request.old_fields = inventory.old_field_warnings(key, &name);
        let opened = match open_target(request).await {
            OpenResult::Open(opened) => opened,
            OpenResult::Late => return,
            OpenResult::Skipped { message, first_failed } => {
                // A failure of a first server says so, without its host: the text of ssh alone does not say which
                // layer failed.
                let message = if first_failed {
                    format!("its first server failed: {message}")
                } else {
                    message
                };
                let said = entry("doctor_fail", Some(label), Some(&name), &message);
                self.lines
                    .report(Who::Project(project.name), false, said, &hide(), None);
                return;
            }
        };
        // The listener of a tunnel accepts connections while the check runs.
        let release = hold_tunnel(Some(opened.opened()));
        let check = if self.stop.stopping() {
            None
        } else {
            let context = CheckCtx {
                env: &project.env,
                secrets: opened.secrets(),
                time_limit: self.host.doctor_limits.check,
                stop: self.stop.receiver(),
                opened: opened.opened(),
                extra_ca_bundle: project.bundle.as_deref(),
            };
            self.check(&*kind, context).await
        };
        drop(release);
        // The target is closed also after a panic at its line.
        let reported = catch_unwind(AssertUnwindSafe(|| {
            if let Some((ok, detail)) = check {
                self.ok += usize::from(ok);
                let hidden = hide();
                let detail = clip(&hide_secrets(&project.private.hide(&detail), &hidden, true), DETAIL_MAX);
                let said = entry("doctor_ok", Some(label), Some(&name), &detail);
                self.lines.report(Who::Project(project.name), ok, said, &hidden, None);
            }
        }));
        opened.close(&project.env).await;
        if let Err(panic) = reported {
            resume_unwind(panic);
        }
    }

    // One port forward with a new server or cluster: OK with "connected", or the version of a new cluster, or FAIL with
    // what its route said, without a host, an address or a path.
    async fn forward(&mut self, project: Option<&str>, forward: &OwnerForward, masters: &Routes) {
        let result = masters.open(&forward.route, None).await;
        if self.stop.stopping() {
            return;
        }
        let ok = result.error.is_none();
        self.forwards_ok += usize::from(ok);
        let message = match (&result.error, &result.version) {
            (Some(error), _) => hide_route(error),
            (None, Some(version)) => format!("server {version}"),
            (None, None) => "connected".into(),
        };
        let said = entry("doctor_ok", Some(OWNER_LABEL), Some(&forward.name), &message);
        self.lines.report(Who::Project(project), ok, said, &[], None);
    }

    // One project with a loaded inventory and no live session: the socket paths of start, then each selected target in a
    // temporary state folder, removed at the end. `credentials` are the variables of every loaded inventory: no target
    // gets any of them in its env.
    async fn project(
        &mut self,
        name: Option<&str>,
        inventory: &Arc<Inventory>,
        picked: &Result<Selection, String>,
        credentials: &[String],
        trusted: Option<&Trusted>,
        store: &Arc<dyn Store>,
    ) -> Result<(), String> {
        let kinds = self.host.kinds.clone();
        let own = paths::with_project(self.env, name);
        let held: Env = inventory
            .credential_variables(&kinds)
            .into_iter()
            .filter_map(|variable| {
                let value = self.env.get(&variable)?.clone();
                Some((variable, value))
            })
            .collect();
        let held_values: Held = Arc::new(Mutex::new(held.values().cloned().collect()));
        let hidden = || lock(&held_values).clone();
        let selection = match picked {
            Ok(selection) => selection,
            Err(error) => {
                self.lines.fail(name, "targets", error, &hidden());
                return Ok(());
            }
        };
        if selection.targets.is_empty() && selection.ports.is_empty() {
            self.lines.fail(name, "targets", "nothing selected", &hidden());
            return Ok(());
        }
        self.total += selection.targets.len();
        self.forwards += selection.ports.len();
        let inventories = other_inventories(&own)?;
        let secret = every_secret_file(inventory, &inventories, &kinds)?;
        let ports = used_ports(&own, &inventories, &kinds)?;
        let bare = without_variables(&own, credentials);
        // A variable, the command of the inventory, then the store; never a question. The command gets no credential
        // variable of any valid inventory file, of this project or of another one.
        let command_env = without_variables(&bare, &every_credential(&own, &inventories, &kinds)?);
        let mut sources = Sources::new(store.clone(), self.terminal.clone(), command_env.clone());
        sources.held = held;
        sources.commands = commands_of(inventory);
        sources.stop = Some(self.stop.receiver());
        sources.refs = inventory.references().to_vec();
        let lookup = Arc::new(SecretSources::new(sources));
        let routes = routes_of(&kinds, inventory, selection);
        let targets: Vec<Value> = selection
            .targets
            .iter()
            .map(|(_, t)| Value::Object(t.clone()))
            .collect();
        let targets: Vec<&Value> = targets.iter().collect();
        for text in inventory.shared_old_field_warnings(&targets, &forwards_of(inventory, selection)) {
            self.lines.warn(Who::Project(name), &text, "inventory");
        }
        if let Err(error) = prepare_targets(&inventory.kinds(&kinds), selection, &bare) {
            self.lines.fail(name, "sockets", &error, &hidden());
        }
        let cluster = cluster_of(inventory, &ports);
        // The shared connection of a first server, in the state folder that start will use: opens nothing here.
        let look = route_masters(RoutesSetup {
            env: bare.clone(),
            session_dir: paths::session_dir(&bare)?,
            logins: None,
            routes: routes.clone(),
            cluster: cluster.clone(),
            stop: None,
            own_tunnel: false,
            start_ms: None,
        });
        let looked = check_route_sockets(&routes, &look);
        look.close_all().await;
        if let Err(error) = looked {
            self.lines.fail(name, "sockets", &error, &hidden());
        }
        // What a ksproxy start that did not end left of the private files; the next start removes them.
        if !left_secret_files(&paths::session_dir(&bare)?).is_empty() {
            self.lines.warn(Who::Project(name), LEFT_PRIVATE, "session");
        }
        let folder = Folder(make_doctor_folder(self.env, self.pid, DOCTOR_FOLDER)?);
        let open_env = bare.with_state_folder(&folder.0);
        let session = paths::session_dir(&open_env)?;
        // The private files of this run stand in its temporary folder, and go with it.
        let private = Arc::new(PrivateFiles::new(&session, command_env).map_err(|error| error.to_string())?);
        let asked: Arc<Mutex<Option<Arc<dyn Askpass>>>> = Arc::default();
        let logins = Arc::new(self.logins(name, &lookup, &held_values, &private, &asked));
        // A route through a cluster opens only the ssh tunnel of that cluster and the proxy of its forwards.
        let masters = Arc::new(route_masters(RoutesSetup {
            env: open_env.clone(),
            session_dir: session.clone(),
            logins: Some(logins),
            routes: routes.clone(),
            cluster,
            stop: None,
            own_tunnel: true,
            start_ms: None,
        }));
        let mut project = Project {
            name,
            held: held_values,
            lookup,
            ports,
            env: open_env,
            session,
            private: private.clone(),
            files: secret.files,
            files_problem: secret.problem,
            bundle: None,
            store: store.clone(),
            askpass: None,
            asked,
        };
        // After a panic what the project holds is closed too, and the run stops.
        let done = match caught(self.opened(&mut project, inventory, selection, &routes, &masters, trusted)).await {
            Some(done) => done,
            None => {
                self.stop.stopper.fire("error: internal error");
                Ok(None)
            }
        };
        // The shared connections of this project live for its run: closed before its temporary folder is removed.
        masters.close_all().await;
        if let Ok(Some(helper)) = &done {
            helper.close().await;
        }
        private.close();
        drop(folder);
        done.map(|_| ())
    }

    // Everything of a project that stands in its temporary folder; gives the helper of the saved passwords to close.
    async fn opened(
        &mut self,
        project: &mut Project<'_>,
        inventory: &Arc<Inventory>,
        selection: &Selection,
        routes: &RouteList,
        masters: &Arc<Routes>,
        trusted: Option<&Trusted>,
    ) -> Result<Option<ksp_start::askpass::AskpassRun>, String> {
        let kinds = self.host.kinds.clone();
        let name = project.name;
        let hidden = |held: &Held| lock(held).clone();
        paths::ensure_dir(&paths::socket_dir(&project.env)?)?;
        paths::ensure_dir(&project.session)?;
        project.bundle = write_bundle(&project.session, trusted)?;
        let prepared: Prepared = match prepare_targets(&inventory.kinds(&kinds), selection, &project.env)
            .and_then(|prepared| check_route_sockets(routes, masters).map(|()| prepared))
        {
            Ok(prepared) => prepared,
            Err(error) => {
                self.lines.fail(name, "sockets", &error, &hidden(&project.held));
                return Ok(None);
            }
        };
        // The helper of the saved ssh passwords, only when a login of the project would use one.
        let wanted = AskpassWanted {
            env: &project.env,
            session_dir: &project.session,
            terminal: self.terminal.clone(),
            selection,
            routes,
            clusters: &clusters_of(inventory, routes),
        };
        let helper = match open_askpass(wanted).await {
            Ok(helper) => helper,
            Err(error) => {
                let message = format!("the ssh helper could not start: {error}");
                self.lines.fail(name, "sockets", &message, &hidden(&project.held));
                return Ok(None);
            }
        };
        project.askpass = helper.as_ref().map(ksp_start::askpass::AskpassRun::askpass);
        lock(&project.asked).clone_from(&project.askpass);
        let stop = self.stop.stopper.clone();
        let stopped = move || *stop.stop.borrow();
        let mut first_servers = false;
        for (kind, target) in &selection.targets {
            if self.stop.stopping() {
                break;
            }
            let at = format!("{}:{}", kind.names().key, name_in(target));
            let route = routes.iter().find(|(key, _)| *key == at).map(|(_, route)| route);
            // Before the first target with a route, every first server of this project, once, as start does.
            if route.is_some() && !first_servers {
                first_servers = true;
                open_first_servers(routes, masters, &stopped).await;
                if self.stop.stopping() {
                    break;
                }
            }
            let tunnel = route.map(|route| TunnelWanted {
                route: route.clone(),
                masters: masters.clone(),
                step: self.host.doctor_limits.tunnel_step,
            });
            let prepared = prepared.get(&at).cloned();
            self.target(project, inventory, kind.clone(), target, tunnel, prepared)
                .await;
        }
        // Then each new server or cluster of the port forwards: its connection is made, as for the route of a target,
        // and a new cluster gives its version. Every first server is open by then, or failed.
        if !first_servers && !selection.ports.is_empty() {
            open_first_servers(routes, masters, &stopped).await;
        }
        for forward in &selection.ports {
            if self.stop.stopping() {
                break;
            }
            self.forward(name, forward, masters).await;
        }
        Ok(helper)
    }

    // The saved passwords of the first servers and of the tunnels of the clusters: looked up as a target's, never
    // remembered; the way out of a refused one is a line of the project, named by the label of that login.
    fn logins(
        &self,
        project: Option<&str>,
        sources: &Arc<SecretSources>,
        held: &Held,
        private: &Arc<PrivateFiles>,
        asked: &Arc<Mutex<Option<Arc<dyn Askpass>>>>,
    ) -> Logins {
        let lookup: LoginLookup = {
            let (sources, held) = (sources.clone(), held.clone());
            Arc::new(
                move |wanted: &str, about: &str| -> Boxed<'static, Result<Found, NotFound>> {
                    let (sources, held) = (sources.clone(), held.clone());
                    let (wanted, about) = (wanted.to_owned(), about.to_owned());
                    Box::pin(async move { keep(held, sources.lookup(&wanted, &about).await) })
                },
            )
        };
        let (lines, held) = (self.lines.clone(), held.clone());
        let project = project.map(str::to_owned);
        let asked = asked.clone();
        let stopper = self.stop.stopper.clone();
        Logins {
            lookup: Some(lookup),
            remember: None,
            private_files: Some(private.clone()),
            askpass: Arc::new(move || lock(&asked).clone()),
            say: Arc::new(move |text: &str, label: &str| {
                let hide = lock(&held).clone();
                lines.said(project.as_deref(), "ssh", label, text, &hide);
            }),
            stopped: Arc::new(move || *stopper.stop.borrow()),
        }
    }
}

// A value that was found is hidden in every line of the project from then on, as a variable's value is.
fn keep(held: Held, got: Result<Found, NotFound>) -> Result<Found, NotFound> {
    if let Ok(found) = &got
        && found.from != "plain"
    {
        lock(&held).push(found.value.clone());
    }
    got
}

// The commands of `secrets` of the inventory, by name.
pub(crate) fn commands_of(inventory: &Inventory) -> BTreeMap<String, Vec<String>> {
    let secrets = inventory.targets().get("secrets").and_then(Value::as_object);
    let secrets = secrets.into_iter().flatten();
    secrets
        .map(|(name, source)| {
            let words = source.get("command").and_then(Value::as_array).into_iter().flatten();
            (name.clone(), words.map(js::to_text).collect())
        })
        .collect()
}

// The port forwards of the inventory that the run tries, for the warnings about shared old fields.
fn forwards_of(inventory: &Inventory, selection: &Selection) -> Vec<ksp_inventory::portforward::Forward> {
    let tried = |name: &str| selection.ports.iter().any(|port| port.name == name);
    let forwards = inventory.forwards().iter().filter(|forward| tried(&forward.name));
    forwards.cloned().collect()
}

// A new cluster of the port forwards checks its version too, and its tunnel needs a port that no other project names.
fn cluster_of(inventory: &Arc<Inventory>, ports: &UsedPorts) -> ClusterOf {
    let inventory = inventory.clone();
    let ports = UsedPorts {
        used: ports.used.clone(),
        unreadable: ports.unreadable.clone(),
        reason: ports.reason.clone(),
    };
    Arc::new(move |name: &str, _| {
        let target = inventory.forward_cluster(name).cloned().unwrap_or_default();
        let own = inventory.new_clusters().contains(&name);
        let port = target
            .get("tunnel")
            .and_then(|tunnel| tunnel.get("localPort"))
            .and_then(Value::as_i64);
        let problem = if own { port_taken(port, &ports) } else { None };
        Cluster {
            target,
            open: true,
            own,
            problem,
        }
    })
}

/// Runs `ksproxy doctor` for the projects; `every_project` with `--all-projects`: then a project that runs is skipped,
/// as start skips it, which is no failure. `env` is the root environment, without a project. 0 when every line is OK,
/// else 1.
pub(crate) async fn doctor(
    host: &Host,
    projects: &[Option<String>],
    every_project: bool,
    args: &StartArgs,
    env: &Env,
) -> Result<i32, String> {
    let signals = match &host.signals {
        Some(signals) => signals.clone(),
        None => ProcessSignals::listen().map_err(|error| error.to_string())?,
    };
    let stop = Stop::new(&signals);
    // One terminal for the run: doctor asks no question for a secret, only the passphrase of the store.
    let terminal = host.terminal_or_own(signals.interrupt());
    let several = every_project || projects.len() > 1;
    // The lines of every project have the same columns, from the same list of names. The lines are never cut.
    let printer = |project: Option<&str>| {
        LogPrinter::new(
            &host.kinds,
            PrinterOptions {
                format: Format::Default,
                project,
                several,
                verbose: false,
                max_name: usize::MAX,
                rule_text: None,
            },
        )
    };
    let lines = Arc::new(Lines {
        stdout: host.io.stdout.clone(),
        env: env.clone(),
        projects: Mutex::new(projects.iter().map(|p| (p.clone(), printer(p.as_deref()))).collect()),
        run: Mutex::new(printer(None)),
        stop: stop.stopper.clone(),
        alive: AtomicBool::new(true),
        failed: AtomicUsize::new(0),
        several,
    });
    let set_names = |names: &[OwnedName]| {
        let named = || {
            names.iter().map(|name| match name {
                OwnedName::Whole(name) => Named::Whole(name),
                OwnedName::Target(project, target) => Named::Target {
                    project: project.as_deref(),
                    target,
                },
            })
        };
        lock(&lines.run).set_names(named());
        for printer in lock(&lines.projects).values_mut() {
            printer.set_names(named());
        }
    };
    // Who can change the inventory files, before anything is read or opened.
    let asked: Vec<Option<&str>> = projects.iter().map(Option::as_deref).collect();
    let access = check_access(&asked, env, &Checker::own())?;
    if access.refusal.is_some() {
        set_names(&[OwnedName::Whole(PERMISSIONS.to_owned())]);
        let message = refusal_text(&access.problems, "the inventory");
        lines.report(Who::Run, false, message_entry(&message), &[], Some(PERMISSIONS));
        return Ok(1);
    }
    let mut skipped = Vec::new();
    let mut projects = projects.to_vec();
    if every_project {
        projects = not_running(&projects, env, &mut |project, pid| {
            skipped.push((project.map(str::to_owned), pid));
        });
        if projects.is_empty() {
            lines.write(&format!("{EVERY_RUNNING}: nothing to check\n"));
            return Ok(0);
        }
    }
    // Everything the lines name is read before the first line, so that every line has the width of the longest name.
    let mut loaded = Vec::new();
    for project in &projects {
        loaded.push(match load_project(&host.kinds, project.as_deref(), env) {
            Ok(inventory) => Ok(Arc::new(inventory)),
            Err(NotLoaded::Inventory(error)) => Err(error),
            Err(NotLoaded::Other(error)) => return Err(error),
        });
    }
    let sessions: Vec<Option<Value>> = projects.iter().map(|p| running_session(p.as_deref(), env)).collect();
    let mut picks = Vec::new();
    for (inventory, session) in loaded.iter().zip(&sessions) {
        picks.push(match inventory {
            Ok(inventory) if session.is_none() => Some(selection_of(host, inventory, args).await),
            _ => None,
        });
    }
    let skipped_names = skipped
        .iter()
        .map(|(project, _)| OwnedName::Whole(lines.check_name(Who::Project(project.as_deref()), "session")));
    let mut names: Vec<OwnedName> = skipped_names.collect();
    for (project, picked) in projects.iter().zip(&picks) {
        names.push(OwnedName::Whole(
            lines.check_name(Who::Project(project.as_deref()), "inventory"),
        ));
        if let Some(Ok(selection)) = picked {
            let chosen = chosen_names(project.as_deref(), selection).into_iter();
            names.extend(chosen.map(|one| OwnedName::Target(one.project, one.target)));
        }
    }
    set_names(&names);
    for (project, pid) in &skipped {
        // The printer of a skipped project: it is one of those that were asked for.
        let said = entry("target_skipped", None, None, &format!("already running (pid {pid})"));
        lines.show(Who::Project(project.as_deref()), said, &[], Some("session"));
    }
    for (project, inventory) in projects.iter().zip(&loaded) {
        let file = paths::inventory_path(&paths::with_project(env, project.as_deref()))?;
        let who = Who::Project(project.as_deref());
        lines.precheck(
            who,
            "inventory",
            inventory.as_ref().err().cloned(),
            &format!("loaded {file}"),
        );
    }
    for (project, session) in projects.iter().zip(&sessions) {
        let running = session.as_ref().map(|session| {
            let pid = session.get("pid").map_or_else(|| "undefined".into(), js::to_text);
            format!(
                "a session of project {} is running (pid {pid}): start would stop here; see ksproxy status",
                name_of(project.as_deref())
            )
        });
        lines.precheck(
            Who::Project(project.as_deref()),
            "session",
            running,
            "no session is running",
        );
    }
    let inventories: Vec<&Inventory> = loaded.iter().filter_map(|one| one.as_deref().ok()).collect();
    let named = check_named(&inventories, &Checker::own());
    if named.refusal.is_some() {
        let message = refusal_text(&named.problems, "a file that the inventory names");
        lines.report(Who::Run, false, message_entry(&message), &[], Some(PERMISSIONS));
        return Ok(1);
    }
    let credentials: Vec<String> = inventories
        .iter()
        .flat_map(|inventory| inventory.credential_variables(&host.kinds))
        .collect();
    // The store, and the keychain program it may run, get no credential variable of any valid inventory file.
    let store: Arc<dyn Store> = match &host.read_store {
        Some(store) => store.clone(),
        None => {
            let mut names = credentials.clone();
            names.extend(host.every_credential(env)?);
            Arc::new(host.vault_without(env, &names, terminal.clone())?)
        }
    };
    // The extra CA files of every loaded inventory and of --extra-ca-file, trusted once by the whole process.
    let mut files: Vec<CaFile> = inventories.iter().flat_map(|inventory| extra_cas(inventory)).collect();
    files.extend(args.extra_ca_files.iter().map(|(written, path)| CaFile {
        written: written.clone(),
        path: path.clone(),
    }));
    let said: Mutex<Vec<String>> = Mutex::default();
    let trusted = apply_extra_cas(&files, env, &|line: &str| lock(&said).push(line.to_owned()));
    let text = lock(&said).join("; ");
    match &trusted {
        Ok(None) => {}
        // A certificate that has expired fails the line too: the CAs were set, so every target is still checked, and
        // the FAIL alone makes doctor give 1.
        Ok(Some(_)) => {
            let expired = lock(&said).iter().any(|line| line.ends_with(", expired"));
            lines.precheck(Who::Run, "extra CAs", expired.then(|| text.clone()), &text);
        }
        Err(error) => lines.precheck(Who::Run, "extra CAs", Some(error.message.clone()), &text),
    }
    let pid = i32::try_from(std::process::id()).unwrap_or(i32::MAX);
    // What a killed ksproxy left, before anything opens: first the programs it started.
    for line in started::end_leftovers(env, pid, None).await {
        match line.strip_prefix("WARN ") {
            Some(warning) => lines.warn(Who::Run, warning, "leftovers"),
            None => lines.precheck(Who::Run, "leftovers", None, &line),
        }
    }
    // What a killed doctor left: its proxies and ssh masters are stopped, its folder removed.
    for line in reap_doctor_folders(&without_variables(env, &credentials), pid, &host.kinds).await? {
        lines.precheck(Who::Run, "leftovers", None, &line);
    }
    let mut run = Run {
        host,
        env,
        lines: lines.clone(),
        stop,
        terminal,
        flag_cas: args.extra_ca_files.iter().map(|(_, path)| path.clone()).collect(),
        pid,
        ok: 0,
        total: 0,
        forwards_ok: 0,
        forwards: 0,
    };
    let trust_failed = trusted.is_err();
    let trusted = trusted.ok().flatten();
    for ((project, inventory), (session, picked)) in projects.iter().zip(&loaded).zip(sessions.iter().zip(&picks)) {
        if run.stop.stopping() {
            break;
        }
        if let (Ok(inventory), None, Some(picked), false) = (inventory, session, picked, trust_failed) {
            run.project(
                project.as_deref(),
                inventory,
                picked,
                &credentials,
                trusted.as_ref(),
                &store,
            )
            .await?;
        }
    }
    if run.stop.stopping() {
        let reason = lock(&run.stop.stopper.reason).clone().unwrap_or_default();
        let message = format!("stopped: {reason}");
        lines.report(Who::Run, false, message_entry(&message), &[], Some("doctor"));
    }
    let forwards = if run.forwards == 0 {
        String::new()
    } else {
        format!("; {} of {} port forwards OK", run.forwards_ok, run.forwards)
    };
    lines.write(&format!("{} of {} targets OK{forwards}\n", run.ok, run.total));
    Ok(i32::from(lines.failed.load(Ordering::SeqCst) > 0))
}

// A name of a line, for the width of the name column.
enum OwnedName {
    Whole(String),
    Target(Option<String>, String),
}

fn extra_cas(inventory: &Inventory) -> Vec<CaFile> {
    let list = inventory.targets().get("extraCaFiles").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(CaFile {
                written: entry.get("written")?.as_str()?.to_owned(),
                path: entry.get("path")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // test/kind-live.test.js, `stopSignals`: a stop reaches every receiver given so far, and one given after it is
    // stopped already. In Node each open has a signal of its own; here all are receivers of one channel.
    #[tokio::test]
    async fn a_stop_is_seen_by_the_receivers_given_before_it_and_after_it() {
        let signals = ProcessSignals::listen().expect("the signals");
        let stop = Stop::new(&signals);
        let given = [stop.receiver(), stop.receiver()];
        assert!(given.iter().all(|one| !*one.borrow()));
        signals.send(Signal::Interrupt);
        assert!(stop.stopping());
        for mut one in given.into_iter().chain([stop.receiver()]) {
            assert!(*one.borrow());
            one.wait_for(|stopped| *stopped).await.expect("the stop");
        }
    }
}
