//! `start` of src/start.js.

mod again;
mod finish;
mod health;
#[cfg(test)]
mod locks;
mod opens;
mod output;
mod page;
#[cfg(test)]
mod probes;
mod state;
#[cfg(test)]
mod told;

use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use ksp_base::http::send::Fetch;
use ksp_base::traits::{Hook, Kind, Kinds, OwnerTerminal, RecordCtx};
use ksp_base::trust::{CaFile, Trusted};
use ksp_base::{Env, Object, audit, paths};
use ksp_secrets::vault_access::VaultAccess;
use ksp_wire::log_format::{Format, LogPrinter, MAX_NAME, PrinterOptions};
use tokio::sync::{broadcast, watch};

use crate::input::Input;
use crate::io::Io;
use crate::live::Rows;
use crate::many::{Session, SharedPage};
use crate::screen_host::{Reconnect, Registered, ScreenHost};
use crate::signals::{ProcessSignals, Signal};
use crate::targets::{Named, Picker, Selection};

pub(crate) use page::{left_of, open_web_page};
pub use state::Limits;

use output::{Output, OutputSetup, lock};
use state::{Facts, Run, Slot};

/// The WARN of a target whose call service could not start.
const CALLS_OFF: &str = "calls are off: could not start the call service";

#[derive(Default)]
pub struct StartOptions {
    pub all: bool,
    pub verbose: bool,
    /// `--view`.
    pub web: bool,
    pub named: Named,
    /// `--log-format`; with one there is no table.
    pub log_format: Option<Format>,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            health_wait: Duration::from_millis(6000),
            ping_second: Duration::from_millis(1000),
            log_bytes: audit::MAX_LOG_BYTES,
            follow: ksp_wire::log_follow::FOLLOW_INTERVAL,
            opening_ms: ksp_base::opening_line::OPENING_MS,
            call_wait: Duration::from_millis(3000),
            reconnect_stop: Duration::from_millis(30000),
            tunnel_step: None,
            tunnel_close: None,
            forward_start_ms: None,
            close: Default::default(),
        }
    }
}

// What a test of this crate that looks at the run takes it with.
#[cfg(test)]
type Made = Arc<dyn Fn(&Arc<Run>) + Send + Sync>;

/// What a test puts in place of a part of `host` of the JavaScript.
#[derive(Default)]
pub struct Hooks {
    /// `checkbox`: the picker, asked also where standard input is no terminal.
    pub picker: Option<Arc<dyn Picker>>,
    /// `openBrowser`.
    pub open_browser: Option<Hook>,
    /// A review service that cannot start.
    pub fail_review: Option<String>,
    /// A call service that cannot start.
    pub fail_calls: Option<String>,
    /// A control socket that cannot be opened (`Err`), or none at all (`Ok`).
    pub control: Option<Result<(), String>>,
    /// What the review service sends its requests with.
    pub review_client: Option<Arc<dyn Fetch>>,
    #[cfg(test)]
    made: Option<Made>,
    /// Holds back the task that takes the stop of `start_many`, until it turns true.
    #[cfg(test)]
    pub(crate) hold_stop: Option<tokio::sync::watch::Receiver<bool>>,
}

/// `host` of `start` and `startMany`, as the command line gives it. The part adds what its own tests replace.
#[non_exhaustive]
pub struct Host {
    pub kinds: Arc<Kinds>,
    pub io: Io,
    pub input: Input,
    pub signals: ProcessSignals,
    /// The full screen of `--interactive`; its rows and its terminal then go in the two fields below.
    pub screen: Option<Arc<dyn ScreenHost>>,
    pub rows: Option<Rows>,
    pub terminal: Option<Arc<dyn OwnerTerminal>>,
    pub extra_ca_files: Vec<CaFile>,
    pub limits: Limits,
    pub hooks: Hooks,
}

impl Host {
    pub fn new(kinds: Arc<Kinds>, io: Io, input: Input, signals: ProcessSignals) -> Host {
        Host {
            kinds,
            io,
            input,
            signals,
            screen: None,
            rows: None,
            terminal: None,
            extra_ca_files: Vec::new(),
            limits: Limits::default(),
            hooks: Hooks::default(),
        }
    }
}

/// What the run is given besides what it holds in `Run`.
pub(crate) struct Begin {
    env: Env,
    io: Io,
    input: Input,
    signals: ProcessSignals,
    all: bool,
    named: Named,
    verbose: bool,
    /// No `--log-format`: there is a table.
    tabled: bool,
    names_given: bool,
    several: bool,
    terminal_label: String,
    extra_ca_files: Vec<CaFile>,
    trusted: Option<Option<Arc<Trusted>>>,
    permissions_checked: bool,
    all_credentials: Vec<String>,
    vault: Option<Arc<VaultAccess>>,
    picker: Option<Arc<dyn Picker>>,
    open_browser: Option<Hook>,
    fail_review: Option<String>,
    fail_calls: Option<String>,
    control: Option<Result<(), String>>,
    review_client: Option<Arc<dyn Fetch>>,
    every_ready: Option<watch::Receiver<bool>>,
    ready: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The turns of the last lines: those of the run with `start_many`.
    last_lines: crate::many::Turns,
    /// `--view`.
    web: bool,
    /// For a session of `start_many`: its page, None when it has none.
    shared_page: Option<Option<SharedPage>>,
}

// A task that ends with its guard.
struct Ends(tokio::task::JoinHandle<()>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// SIGINT, SIGTERM and SIGHUP stop the run.
async fn heed(run: Weak<Run>, mut signals: broadcast::Receiver<Signal>) {
    loop {
        let reason = match signals.recv().await {
            Ok(signal) => state::reason_of(signal),
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let Some(reason) = reason else {
            continue;
        };
        let Some(run) = run.upgrade() else {
            return;
        };
        run.request_stop(Some(reason), false);
    }
}

pub(crate) fn targets_of_kind(selection: &Selection, key: &str) -> Vec<Object> {
    let chosen = selection.targets.iter().filter(|(kind, _)| kind.names().key == key);
    chosen.map(|(_, target)| target.clone()).collect()
}

/// The record of the entry of a slot, with the `maxOutputKiB` of its inventory entry when it has one: the same for every
/// kind.
// The kind is asked, so no lock of the run is held by who calls.
fn record_of(facts: &Facts, of: &Recorded, reviewed: bool) -> Object {
    let key = of.kind.names().key;
    let selected = targets_of_kind(&facts.selection, key);
    let mut record = of.kind.record(
        &of.opened,
        &RecordCtx {
            env: &facts.env,
            selected: &selected,
            secret_files: &facts.secret_files,
            reviewed,
        },
    );
    if let Some(limit) = of.target.get("maxOutputKiB") {
        record.insert("maxOutputKiB".into(), limit.clone());
    }
    record
}

/// What the record of an open slot is made from.
struct Recorded {
    kind: Arc<dyn ksp_base::traits::Kind>,
    target: Object,
    opened: Arc<ksp_base::traits::Opened>,
}

impl Recorded {
    fn of(slot: &Slot) -> Option<Recorded> {
        let (opened, _) = slot.entry.as_ref()?;
        Some(Recorded {
            kind: slot.kind.clone(),
            target: slot.target.clone(),
            opened: opened.clone(),
        })
    }
}

// The control socket of the owner's reconnect requests, once the session is ready, and the handle that the screen takes.
// When the socket cannot be opened, start says so and runs on without it.
fn serve_reconnects(run: &Arc<Run>, begin: &Begin, control_off: &str) {
    let control = match &begin.control {
        Some(Ok(())) => None,
        Some(Err(error)) => Some(Err(error.clone())),
        None => Some(Ok(())),
    };
    if control.is_none() && run.screen.is_none() {
        return;
    }
    let handle = reconnect_handle(run, begin.every_ready.clone());
    if let (Some(screen), Some(facts)) = (&run.screen, run.facts.get()) {
        screen.register(Registered {
            project: run.out.project.clone(),
            reconnect: handle.clone(),
            vault: facts.vault.clone(),
            rule_text: ksp_web::rules_history::rule_lookup(run.kinds.clone(), &begin.env),
            item: item_of(Arc::downgrade(run)),
        });
    }
    let Some(control) = control else {
        return;
    };
    let opened = control.and_then(|()| {
        let facts = run.facts.get().ok_or_else(|| "not ready".to_owned())?;
        crate::reconnect::control_server(&paths::control_socket_path(&facts.env)?, handle)
    });
    match opened {
        Ok(server) => *lock(&run.control) = Some(server),
        Err(_) => run.out.say(control_off),
    }
}

fn item_of(run: Weak<Run>) -> crate::screen_host::ItemOf {
    Arc::new(move |name: &str| {
        let run = run.upgrade()?;
        let slots = lock(&run.slots);
        let slot = slots.iter().find(|slot| slot.name() == name)?;
        Some(item(&*slot.kind, &slot.target))
    })
}

// The item of the web page for a target of the table, for the box of `v`.
fn item(kind: &dyn Kind, target: &Object) -> ksp_web::fields::Item {
    ksp_web::fields::Item {
        kind: kind.names().key.to_owned(),
        base: (kind.base_key() != kind.names().key).then(|| kind.base_key().to_owned()),
        target: Some(target.clone()),
        raw: Some(target.clone()),
        forward: None,
    }
}

// Each reconnect runs as a task of its own and is counted while it runs, so that a stop waits for it.
fn reconnect_handle(run: &Arc<Run>, every_ready: Option<watch::Receiver<bool>>) -> Reconnect {
    let inner = crate::reconnect::reconnect(Arc::new(again::Adapter {
        run: Arc::downgrade(run),
        every_ready,
    }));
    let running = run.reconnects.clone();
    Arc::new(move |name, reply| {
        let (inner, running) = (inner.clone(), running.clone());
        running.send_modify(|count| *count += 1);
        let going = tokio::spawn(async move {
            // Counted down also when it panics.
            struct Done(watch::Sender<usize>);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.send_modify(|count| *count -= 1);
                }
            }
            let _done = Done(running);
            inner(name, reply).await
        });
        Box::pin(async move { going.await.unwrap_or(false) })
    })
}

/// `start` of one project; `env` names it. The exit code, or what Node throws.
///
/// Its end is in one order; the times are the most that a step is waited for: the screen closes; the control server
/// (2 s); the health round (6 s); the call server (2 s); the reconnects (30 s, after which they write nothing more); the
/// follower of the log; the review server (2 s); the owner ports; `close_forwards`; the targets, at once, each with its
/// tunnel; `close_all`; the private files; the askpass helper; then the session file, the CA bundle and the socket
/// folder.
pub async fn start(options: StartOptions, env: Env, host: Host) -> Result<i32, String> {
    start_in(options, env, host, None).await
}

/// `start` of a project of `start_many`, with what that shares with it in `session`.
pub(crate) async fn start_in(
    options: StartOptions,
    env: Env,
    host: Host,
    mut session: Option<Session>,
) -> Result<i32, String> {
    // Before anything else, so that no signal is lost. One subscriber lives to the end, so that the claim on the stop
    // signals always has someone who hears them.
    let [heard, pending] = session
        .as_mut()
        .and_then(|session| session.signals.take())
        .unwrap_or_else(|| [host.signals.subscribe(), host.signals.subscribe()]);
    let project = paths::project_of(&env)?.map(str::to_owned);
    let Host {
        kinds,
        io,
        input,
        signals,
        screen,
        rows,
        terminal,
        extra_ca_files,
        limits,
        hooks,
    } = host;
    let line_streams = session.is_some();
    let rows = rows.unwrap_or_else(|| Rows::new(&io, &env, &signals, None));
    // The run, which what is made before it reaches.
    let link: Arc<OnceLock<Weak<Run>>> = Arc::default();
    let terminal = terminal.unwrap_or_else(|| {
        let (link, send) = (link.clone(), signals.interrupt());
        let interrupt = Arc::new(move || {
            // At once, so that nothing is asked after it.
            if let Some(run) = link.get().and_then(Weak::upgrade) {
                run.request_stop(Some("Ctrl-C"), false);
            }
            send();
        });
        rows.guard(input.terminal_of_start(&io, interrupt))
    });
    let mut printer = LogPrinter::new(
        &kinds,
        PrinterOptions {
            format: options.log_format.clone().unwrap_or(Format::Default),
            project: project.as_deref(),
            several: session.as_ref().is_some_and(|session| session.several),
            verbose: options.verbose,
            max_name: MAX_NAME,
            rule_text: Some(ksp_web::rules_history::rule_lookup(kinds.clone(), &env)),
        },
    );
    if let Some(session) = &session {
        printer.set_names(session.log_names.iter().map(|one| ksp_wire::log_format::Named::Target {
            project: one.project.as_deref(),
            target: &one.target,
        }));
    }
    let tabled = options.log_format.is_none();
    let out = Arc::new(Output::new(OutputSetup {
        io: io.clone(),
        line_streams,
        env: env.clone(),
        rows,
        printer,
        table: session
            .as_ref()
            .and_then(|session| session.table.clone())
            .filter(|_| tabled),
        project,
        format: options.log_format.clone(),
        closed: {
            let link = link.clone();
            Box::new(move || {
                if let Some(run) = link.get().and_then(Weak::upgrade) {
                    run.request_stop(Some("output closed"), false);
                }
            })
        },
    }));
    let mut run = Run::new(
        kinds,
        out,
        limits,
        screen,
        terminal,
        session.as_ref().map(|session| session.ended.clone()),
        hooks.open_browser.clone(),
    );
    if let Some(session) = &session {
        run.stop = session.halt.clone();
        run.ending = Some(session.ending.clone());
        run.halted = Some(session.stop.clone());
    }
    let run = Arc::new(run);
    *lock(&run.pending) = Some(pending);
    let _ = link.set(Arc::downgrade(&run));
    #[cfg(test)]
    if let Some(made) = &hooks.made {
        made(&run);
    }
    let hears = heed(Arc::downgrade(&run), heard);
    // start_many stops a session with a close reason of its own, such as another project stopped.
    let told = session.as_ref().map(|session| {
        #[cfg(test)]
        let hold = hooks.hold_stop.clone();
        let mut asked = session.stop.clone();
        let run = Arc::downgrade(&run);
        async move {
            let Ok(reason) = asked.wait_for(Option::is_some).await.map(|reason| reason.clone()) else {
                return;
            };
            #[cfg(test)]
            if let Some(mut hold) = hold {
                hold.wait_for(|go| *go).await.ok();
            }
            if let Some(run) = run.upgrade() {
                run.request_stop(reason.as_deref(), false);
            }
        }
    });
    let mut begin = Begin {
        env,
        io,
        input,
        signals,
        all: options.all,
        named: options.named,
        verbose: options.verbose,
        tabled,
        web: options.web,
        names_given: false,
        several: false,
        terminal_label: String::new(),
        extra_ca_files,
        trusted: None,
        permissions_checked: false,
        all_credentials: Vec::new(),
        vault: None,
        picker: hooks.picker,
        open_browser: hooks.open_browser,
        fail_review: hooks.fail_review,
        fail_calls: hooks.fail_calls,
        control: hooks.control,
        review_client: hooks.review_client,
        every_ready: None,
        ready: None,
        last_lines: crate::many::Turns::default(),
        shared_page: None,
    };
    if let Some(session) = session {
        begin.names_given = true;
        begin.several = session.several;
        begin.terminal_label = session.label;
        begin.trusted = Some(session.extra_cas.map(Arc::new));
        begin.permissions_checked = true;
        begin.all_credentials = session.all_credentials;
        begin.vault = session.vault;
        begin.every_ready = Some(session.every_ready);
        begin.ready = Some(session.ready);
        begin.last_lines = session.last_lines;
        begin.shared_page = Some(session.web);
    }
    // A panic ends the run as an error does, with everything closed.
    let run_to_end = async {
        let result = match state::caught(Box::pin(opens::run(&run, begin))).await {
            Ok(result) => result,
            Err(panic) => Ok(run.ended_by_error(&panic).await),
        };
        lock(&run.kept).clear();
        lock(&run.reviewer_keys).clear();
        if let Some(sources) = run.sources.get() {
            sources.clear();
        }
        run.cleanup().await;
        // A panic of a step of the clean-up leaves no session file and no socket behind, and gives 1.
        if run.broke.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(1);
        }
        result
    };
    // A session of start_many hears its stops on the one task of all sessions, so that they act on them in the order of
    // the projects, as Node does, and their CLOSING rows come in that order. A start of its own hears them on tasks of
    // their own.
    let Some(told) = told else {
        let _signals = Ends(tokio::spawn(hears));
        return run_to_end.await;
    };
    let stops = async {
        tokio::join!(biased; hears, told);
        std::future::pending().await
    };
    tokio::select! {
        biased;
        never = stops => never,
        result = run_to_end => result,
    }
}

#[cfg(test)]
mod item_tests {
    use super::item;
    use ksp_web::fields::fields_of;
    use serde_json::json;

    // The box of `v` of a target of an own kind shows the rows of a command target, its env rows among them.
    #[test]
    fn the_box_of_a_target_of_an_own_kind_has_the_rows_of_command() {
        let kinds = ksp_kinds::all();
        let own = ksp_base::own::checked_kind(&kinds, "shop", &json!({ "program": "/usr/bin/env" })).unwrap();
        let target = json!({ "name": "shop-eu", "program": "/usr/bin/env", "args": ["--region", "eu"],
            "env": { "SHOP_TOKEN": "env SHOP_TOKEN_EU" }, "plainEnv": ["SHOP_MODE"] });
        let target = target.as_object().cloned().unwrap();
        let rows = |of: &dyn ksp_base::traits::Kind| -> Vec<(String, String)> {
            let rows = fields_of(&item(of, &target));
            rows.into_iter().map(|row| (row.name, row.value)).collect()
        };
        let command = rows(kinds.by_key("command").unwrap());
        assert!(
            command.iter().any(|(_, value)| value.contains("SHOP_TOKEN")),
            "{command:?}"
        );
        assert_eq!(rows(&*own), command);
    }
}
