//! What one run of `start` holds: the slots of its targets, the stop, and what writes the session files from them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::Poll;

use ksp_agent::agent_md::agent_md_text;
use ksp_agent::tools::{OpenState, OpenTarget, Running};
use ksp_base::refs::is_secret_ref;
use ksp_base::traits::{Hook, Kind, Kinds, Opened, OwnerTerminal, ProbeEvery};
use ksp_base::{Env, Object, js, paths, session};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::projects::UsedPorts;
use ksp_secrets::secret_file::PrivateFiles;
use ksp_secrets::secret_sources::SecretSources;
use ksp_secrets::vault_access::VaultAccess;
use ksp_wire::broker::CallServer;
use ksp_wire::control::ControlServer;
use ksp_wire::log_follow::Follower;
use ksp_wire::review::{ReviewServer, ReviewTargets};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use super::output::{Output, lock};
use crate::askpass::AskpassRun;
use crate::open::OpenedTarget;
use crate::owner_ports::OwnerPorts;
use crate::routes::{RouteList, Routes};
use crate::rule_tester::Registration;
use crate::screen_host::ScreenHost;
use crate::signals::Signal;
use crate::targets::Selection;
use crate::tunnel::TunnelState;

/// The reason of a tunnel whose shared connection does not answer; it has a DOWN text of its own.
pub(super) const TUNNEL_GONE: &str = "tunnel gone";

pub(super) type SendLine = Arc<dyn Fn(&Value) + Send + Sync>;

/// The close reason of a signal that stops a run.
pub(super) fn reason_of(signal: Signal) -> Option<&'static str> {
    match signal {
        Signal::Interrupt => Some("Ctrl-C"),
        Signal::Terminate => Some("terminated"),
        Signal::HangUp => Some("terminal closed"),
        Signal::Resize | Signal::Continue => None,
    }
}

/// `host.limits`, which the tests shorten.
#[derive(Clone)]
pub struct Limits {
    pub health_wait: std::time::Duration,
    /// What one second of `probeEvery` lasts.
    pub ping_second: std::time::Duration,
    pub log_bytes: u64,
    pub follow: std::time::Duration,
    pub opening_ms: u64,
    pub call_wait: std::time::Duration,
    pub reconnect_stop: std::time::Duration,
    pub tunnel_step: Option<std::time::Duration>,
    pub tunnel_close: Option<std::time::Duration>,
    pub forward_start_ms: Option<u64>,
    /// The close limit of each kind by the name of its limit.
    pub close: BTreeMap<String, std::time::Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotState {
    Skipped,
    Open,
    Connecting,
}

/// The refusal of the credential of one opened entry. Only the first reason counts.
pub(super) struct Refusal {
    pub label: &'static str,
    pub name: String,
    pub reason: Mutex<Option<String>>,
    /// A reconnect closed the entry: nothing of it counts any more.
    pub retired: AtomicBool,
}

impl Refusal {
    pub fn reason(&self) -> Option<String> {
        lock(&self.reason).clone()
    }
}

/// The health item of an open slot.
#[derive(Clone)]
pub(super) struct Health {
    pub record: Object,
    pub opened: Arc<Opened>,
    pub secrets: Env,
    pub up: bool,
    pub refused: bool,
    pub tunnel: Option<Arc<TunnelState>>,
    /// `probeEvery` of the kind for this entry.
    pub every: ProbeEvery,
    /// True ends the probe of this entry that runs, and its timer: at a reconnect and at a stop.
    pub cut: Arc<watch::Sender<bool>>,
}

/// One selected target, in the order `start` opens them.
pub(super) struct Slot {
    pub kind: Arc<dyn Kind>,
    pub target: Object,
    /// `KIND:NAME`.
    pub key: String,
    pub route: Option<Object>,
    pub prepared: Option<Value>,
    pub state: SlotState,
    pub opened: Option<OpenedTarget>,
    /// The entry and its secrets while it is open, for calls, the health round and the records.
    pub entry: Option<(Arc<Opened>, Env)>,
    pub record: Option<Object>,
    pub item: Option<Health>,
    pub refusal: Option<Arc<Refusal>>,
    /// One more with each reconnect, so that a health check that began before it can tell.
    pub generation: u64,
    /// The texts of the WARN lines that can be the result of the last reconnect that opened the slot, in order.
    pub warnings: Vec<String>,
    /// The texts of the WARN lines that the command of that reconnect gets before its result.
    pub earlier: Vec<String>,
    /// For a target with `uriEnv`: the server of its last open left open, only in memory.
    pub server: Option<String>,
}

impl Slot {
    pub fn name(&self) -> &str {
        name_of(&self.target)
    }
}

pub(super) fn name_of(target: &Object) -> &str {
    target.get("name").and_then(Value::as_str).unwrap_or_default()
}

/// The calls entry of one brokered target.
pub(super) enum Calls {
    Connecting,
    Open {
        target: Arc<OpenTarget>,
        running: Running,
        /// A reconnect turns it true: a call that runs then ends.
        cut: watch::Sender<bool>,
    },
}

/// What the run made and found before its first open, which the reconnects use too.
pub(super) struct Facts {
    pub env: Env,
    /// The kinds of the inventory, those of ksproxy and its own: the same objects for the whole run.
    pub kinds: Arc<Kinds>,
    pub inventory: Inventory,
    pub selection: Selection,
    pub project: Option<String>,
    pub session_dir: String,
    pub secret_files: Vec<String>,
    pub secret_files_problem: Option<String>,
    pub extra_ca_bundle: Option<String>,
    pub ports: UsedPorts,
    /// The environment of a credential command and of a keychain program.
    pub bare: Env,
    pub vault: Arc<VaultAccess>,
    pub routes: RouteList,
    pub terminal_label: String,
    pub verbose: bool,
    pub in_screen: bool,
}

/// The session record once it is made.
pub(super) struct Record {
    pub dir: String,
    pub session: Object,
}

/// Everything one run holds. What keeps a closure of it holds it by `Weak`.
///
/// **No call leaves `start` while one of these locks is held**: see `locks.rs`, which tests it.
pub(super) struct Run {
    pub kinds: Arc<Kinds>,
    pub out: Arc<Output>,
    pub limits: Limits,
    pub stop: watch::Sender<bool>,
    pub stopping: AtomicBool,
    pub reason: Mutex<Option<String>>,
    pub screen: Option<Arc<dyn ScreenHost>>,
    pub terminal: Arc<dyn OwnerTerminal>,
    /// `host.ended`: the run ended on its own, with something open or not.
    pub ended: Option<Arc<dyn Fn(bool) + Send + Sync>>,
    /// Of a session of `start_many`, before its CLOSING row, and the stop of `start_many` for it (`Session`).
    pub ending: Option<Arc<dyn Fn(bool) -> bool + Send + Sync>>,
    pub halted: Option<watch::Receiver<Option<String>>>,
    pub facts: OnceLock<Facts>,
    /// The session folder and the environment, once this run owns the folders.
    pub folders: OnceLock<(String, Env)>,
    pub slots: Mutex<Vec<Slot>>,
    pub owners: OnceLock<Arc<OwnerPorts>>,
    pub masters: OnceLock<Arc<Routes>>,
    pub private_files: OnceLock<Arc<PrivateFiles>>,
    pub sources: OnceLock<Arc<SecretSources>>,
    pub askpass: Mutex<Option<Arc<AskpassRun>>>,
    pub calls: Mutex<HashMap<String, Calls>>,
    pub review_targets: ReviewTargets,
    pub review: Mutex<Option<Arc<ReviewServer>>>,
    pub call_server: Mutex<Option<CallServer>>,
    pub control: Mutex<Option<ControlServer>>,
    pub follower: Mutex<Option<Arc<Follower>>>,
    pub health: Mutex<Option<HealthTask>>,
    /// The environment of the health checks, once health runs: from then on a new item gets its timer.
    pub probing: OnceLock<Env>,
    /// The tasks of the timers, also those that are ending.
    pub probes: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    pub reconnects: watch::Sender<usize>,
    /// The stop no longer waits for the reconnects: they write no line and no entry.
    pub quiet: AtomicBool,
    pub record: Mutex<Option<Record>>,
    // The names of the files that each kind gave at its last write; its lock is that of the writer of the record.
    kind_files: Mutex<HashMap<String, Vec<String>>>,
    pub session_live: AtomicBool,
    pub first_written: AtomicBool,
    pub stale: AtomicBool,
    pub calls_off: AtomicBool,
    pub review_runs: AtomicBool,
    pub cleaned: tokio::sync::OnceCell<()>,
    /// When the page was told of the stop.
    pub told_stop: OnceLock<std::time::Instant>,
    /// A step of the clean-up panicked.
    pub broke: AtomicBool,
    /// The clean-up panics.
    #[cfg(test)]
    pub fail_clean_up: AtomicBool,
    pub closing_shown: AtomicBool,
    pub closed_shown: AtomicBool,
    /// What a variable gave for a secret of each selected target, for a reconnect.
    pub kept: Mutex<Env>,
    /// What the begin of `start` gave for the key of each reviewer it looked up.
    pub reviewer_keys: Mutex<HashMap<String, Result<String, String>>>,
    /// What sends a line to the page of `--view`.
    pub page: OnceLock<SendLine>,
    /// The rule tester of this project, taken away when the run ends.
    pub tester: OnceLock<Registration>,
    /// The signals that have come and that nothing has looked at yet.
    pub pending: Mutex<Option<broadcast::Receiver<Signal>>>,
    pub told_origins: Mutex<serde_json::Map<String, Value>>,
    /// The variables that hold only a user name, of the targets that were selected.
    pub user_names: Mutex<BTreeSet<String>>,
    /// `host.openBrowser`.
    pub open_browser: Option<Hook>,
}

/// The task of the health round.
pub(super) struct HealthTask {
    pub stop: watch::Sender<bool>,
    /// True while a round runs.
    pub busy: watch::Receiver<bool>,
    pub task: tokio::task::JoinHandle<()>,
}

impl Drop for HealthTask {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Run {
    pub fn new(
        kinds: Arc<Kinds>,
        out: Arc<Output>,
        limits: Limits,
        screen: Option<Arc<dyn ScreenHost>>,
        terminal: Arc<dyn OwnerTerminal>,
        ended: Option<Arc<dyn Fn(bool) + Send + Sync>>,
        open_browser: Option<Hook>,
    ) -> Run {
        Run {
            kinds,
            out,
            limits,
            stop: watch::Sender::new(false),
            stopping: AtomicBool::new(false),
            reason: Mutex::default(),
            screen,
            terminal,
            ended,
            ending: None,
            halted: None,
            facts: OnceLock::new(),
            folders: OnceLock::new(),
            slots: Mutex::default(),
            owners: OnceLock::new(),
            masters: OnceLock::new(),
            private_files: OnceLock::new(),
            sources: OnceLock::new(),
            askpass: Mutex::default(),
            calls: Mutex::default(),
            review_targets: ReviewTargets::default(),
            review: Mutex::default(),
            call_server: Mutex::default(),
            control: Mutex::default(),
            follower: Mutex::default(),
            health: Mutex::default(),
            probing: OnceLock::new(),
            probes: Mutex::default(),
            reconnects: watch::Sender::new(0),
            quiet: AtomicBool::new(false),
            record: Mutex::default(),
            kind_files: Mutex::default(),
            session_live: AtomicBool::new(false),
            first_written: AtomicBool::new(false),
            stale: AtomicBool::new(false),
            calls_off: AtomicBool::new(false),
            review_runs: AtomicBool::new(false),
            cleaned: tokio::sync::OnceCell::new(),
            told_stop: OnceLock::new(),
            broke: AtomicBool::new(false),
            #[cfg(test)]
            fail_clean_up: AtomicBool::new(false),
            closing_shown: AtomicBool::new(false),
            closed_shown: AtomicBool::new(false),
            kept: Mutex::default(),
            reviewer_keys: Mutex::default(),
            page: OnceLock::new(),
            pending: Mutex::default(),
            tester: OnceLock::new(),
            told_origins: Mutex::default(),
            user_names: Mutex::default(),
            open_browser,
        }
    }

    /// Whether a stop was asked. A signal that has come counts at once, before its task has run: a question that ends
    /// at a Ctrl-C returns as soon as the signal is sent.
    pub fn is_stopping(&self) -> bool {
        loop {
            let heard = lock(&self.pending).as_mut().map(broadcast::Receiver::try_recv);
            match heard {
                Some(Ok(signal)) => {
                    if let Some(reason) = reason_of(signal) {
                        self.request_stop(Some(reason), false);
                    }
                }
                Some(Err(broadcast::error::TryRecvError::Lagged(_))) => {}
                _ => break,
            }
        }
        // Also when `start_many` stopped this session and its task has not heard of it yet.
        self.stopping.load(Ordering::SeqCst) || *self.stop.borrow()
    }

    /// The kinds of the inventory once it is loaded, else those of ksproxy.
    pub fn all_kinds(&self) -> Arc<Kinds> {
        self.facts
            .get()
            .map_or_else(|| self.kinds.clone(), |facts| facts.kinds.clone())
    }

    pub fn stopped(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    pub fn any_open(&self) -> bool {
        let targets = lock(&self.slots).iter().any(|slot| slot.state == SlotState::Open);
        targets || self.owners.get().is_some_and(|owners| owners.count() > 0)
    }

    /// `requestStop`. `ended`: the run ended on its own and only its clean-up asks the stop.
    pub fn request_stop(&self, reason: Option<&str>, ended: bool) {
        if let Some(reason) = reason {
            lock(&self.reason).get_or_insert_with(|| reason.to_owned());
        }
        // A stop ends the table without a summary: every line after it is a log line. Before the run says that it stops:
        // a clean-up that hears it goes on at once, and would let the table write a summary that the handler of Node,
        // which runs in one piece, never lets through.
        if !ended
            && !self.stopping.load(Ordering::SeqCst)
            && let Some(table) = self.out.table()
        {
            table.close();
        }
        if self.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        // The full screen gives the terminal back first: CLOSING and the rows after it are lines on the screen.
        if !ended {
            self.close_screen();
            // The page is told of a stop that was asked, not of a run that ended on its own and leaves the others to
            // run.
            self.tell_page(&serde_json::json!({ "stopping": true }));
            let _ = self.told_stop.set(std::time::Instant::now());
        }
        if ended {
            if let Some(tell) = &self.ended {
                tell(self.any_open());
            }
        } else {
            // The value turns before the terminal ends its question, as Node fires its signals first: an open that the
            // end of the question frees finds the stop. Those that wait for it wake only after, when the line of the
            // prompt has ended.
            self.stop.send_if_modified(|stop| {
                *stop = true;
                false
            });
            self.terminal.stop();
        }
        self.stop.send_modify(|stop| *stop = true);
    }

    /// `screen.close()`. A panic of it keeps nothing from the run: the stop and the clean-up go on.
    pub fn close_screen(&self) {
        if let Some(screen) = &self.screen {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| screen.close())).ok();
        }
    }

    /// The `ctx.onRefused` of the entry whose refusal this is.
    pub fn refused(&self, refusal: &Arc<Refusal>, reason: &str) {
        if self.is_stopping()
            || refusal.retired.load(Ordering::SeqCst)
            || !ksp_base::mcp_names::REFUSED_REASONS.contains(&reason)
        {
            return;
        }
        {
            let mut kept = lock(&refusal.reason);
            if kept.is_some() {
                return;
            }
            *kept = Some(reason.to_owned());
        }
        {
            let mut slots = lock(&self.slots);
            let of = |slot: &&mut Slot| slot.refusal.as_ref().is_some_and(|own| Arc::ptr_eq(own, refusal));
            let Some(slot) = slots.iter_mut().find(of) else {
                return;
            };
            // Before the records are made the reason is only kept.
            let Some(record) = &mut slot.record else {
                return;
            };
            mark_refused(record, reason);
            // Written again once the session is live: the first write may have taken the record before this.
            if !self.session_live.load(Ordering::SeqCst) {
                self.stale.store(true, Ordering::SeqCst);
                return;
            }
            let record = record.clone();
            if let Some(item) = &mut slot.item {
                item.up = false;
                item.refused = true;
                item.record = record;
            }
        }
        self.show_refused(refusal, reason);
        if let Err(error) = self.write_session_files(&[]) {
            self.out.say(&error);
        }
    }

    pub fn show_refused(&self, refusal: &Refusal, reason: &str) {
        self.out.lifecycle(down_entry(refusal.label, &refusal.name, reason));
    }

    /// The one writer of the session record. Nothing is written when a stop was asked by the time it begins.
    pub fn write_session_files(&self, kinds: &[Arc<dyn Kind>]) -> Result<(), String> {
        if self.is_stopping() {
            return Ok(());
        }
        // The one writer at a time. Only this lock is held while the kinds are asked.
        let mut kind_files = lock(&self.kind_files);
        let Some(facts) = self.facts.get() else {
            return Ok(());
        };
        let open: Vec<(&'static str, Arc<Opened>)> = lock(&self.slots)
            .iter()
            .filter(|slot| slot.state == SlotState::Open)
            .filter_map(|slot| Some((slot.kind.names().key, slot.entry.as_ref()?.0.clone())))
            .collect();
        let mut made = Vec::new();
        for kind in kinds {
            let entries: Vec<&Opened> = open
                .iter()
                .filter(|(key, _)| *key == kind.names().key)
                .map(|(_, opened)| &**opened)
                .collect();
            let files = kind.session_files(&entries, &facts.env);
            let names: Vec<String> = files.iter().map(|file| file.name.clone()).collect();
            made.push((kind.names().key, names, files));
        }
        // A kind may cut what it lists when it makes its files (the tools of mcp), and the record names what is listed.
        self.list_again(kinds);
        // The records after the files: a refusal that came meanwhile is in them.
        let ports = self.owners.get().map(|owners| owners.list());
        let targets: Vec<Value> = lock(&self.slots)
            .iter()
            .filter_map(|slot| {
                let mut record = slot.record.clone()?;
                if slot.state == SlotState::Connecting {
                    record.insert("state".into(), "connecting".into());
                }
                Some(record.into())
            })
            .collect();
        let (dir, session) = {
            let mut held = lock(&self.record);
            let Some(held) = held.as_mut() else {
                return Ok(());
            };
            if let Some(ports) = ports
                && held.session.contains_key("forwards")
            {
                held.session.insert("forwards".into(), ports.into());
            }
            held.session.insert("targets".into(), targets.into());
            (held.dir.clone(), held.session.clone())
        };
        for (key, names, files) in made {
            for name in kind_files.get(key).into_iter().flatten() {
                if !names.contains(name) {
                    std::fs::remove_file(js::path::join(&[&dir, name])).ok();
                }
            }
            kind_files.insert(key.to_owned(), names);
            for file in files {
                write_file(&js::path::join(&[&dir, &file.name]), &file.text)?;
            }
        }
        let session: Value = session.into();
        write_file(
            &js::path::join(&[&dir, "AGENT.md"]),
            &agent_md_text(&self.kinds, &session),
        )?;
        session::write_session(&dir, &session)
    }

    // The `tools` of the record of each open slot of these kinds, as the kind gives them now.
    fn list_again(&self, kinds: &[Arc<dyn Kind>]) {
        let Some(facts) = self.facts.get() else {
            return;
        };
        let count = lock(&self.slots).len();
        for at in 0..count {
            let found = lock(&self.slots).get(at).and_then(|slot| {
                let asked = kinds.iter().any(|kind| kind.names().key == slot.kind.names().key);
                let listed = slot.record.as_ref().is_some_and(|record| record.contains_key("tools"));
                let open = slot.state == SlotState::Open && asked && listed;
                Some((slot.key.clone(), super::Recorded::of(slot).filter(|_| open)?))
            });
            let Some((key, of)) = found else {
                continue;
            };
            let reviewed = lock(&self.review_targets).contains_key(&key);
            let Some(tools) = super::record_of(facts, &of, reviewed).shift_remove("tools") else {
                continue;
            };
            if let Some(record) = lock(&self.slots).get_mut(at).and_then(|slot| slot.record.as_mut()) {
                record.insert("tools".into(), tools);
            }
        }
    }

    /// The health item of an open slot, from its record and its refusal.
    pub fn health_item(slot: &mut Slot, every: ProbeEvery) {
        let (Some(record), Some((opened, secrets))) = (&slot.record, &slot.entry) else {
            return;
        };
        if let Some(old) = &slot.item {
            old.cut.send_replace(true);
        }
        slot.item = Some(Health {
            every,
            cut: Arc::new(watch::Sender::new(false)),
            record: record.clone(),
            opened: opened.clone(),
            secrets: secrets.clone(),
            up: record.get("state").and_then(Value::as_str) == Some("up"),
            refused: slot.refusal.as_ref().is_some_and(|refusal| refusal.reason().is_some()),
            tunnel: slot
                .opened
                .as_ref()
                .and_then(OpenedTarget::tunnel)
                .map(|tunnel| tunnel.state().clone()),
        });
    }

    /// The new calls entry of an open brokered slot.
    pub fn call_entry(slot: &Slot) -> Option<Calls> {
        let record = slot.record.clone()?;
        let (opened, secrets) = slot.entry.as_ref()?;
        let running = Running::default();
        let cut = watch::Sender::new(false);
        let target = Arc::new(OpenTarget {
            target: record,
            secrets: secrets.clone(),
            opened: opened.clone(),
            running: Some(running.clone()),
            cut: Some(cut.subscribe()),
        });
        Some(Calls::Open { target, running, cut })
    }

    pub fn open_state(&self, key: &str) -> Option<OpenState> {
        match lock(&self.calls).get(key)? {
            Calls::Connecting => Some(OpenState::Connecting),
            Calls::Open { target, .. } => Some(OpenState::Open(target.clone())),
        }
    }

    /// The session object as it is now, for a call.
    pub fn session(&self) -> Value {
        let held = lock(&self.record);
        held.as_ref()
            .map_or_else(|| json!({}), |held| held.session.clone().into())
    }
}

/// What `work` gives, or what is said of a panic that ended it at any step; after that it is not looked at again. What
/// `work` held is dropped with it. **The text of a panic can hold a value: it goes nowhere.**
pub(super) async fn caught<F: std::future::Future>(work: F) -> Result<F::Output, String> {
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(
        |cx| match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work.as_mut().poll(cx))) {
            Ok(Poll::Ready(done)) => Poll::Ready(Ok(done)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(Err("internal error".to_owned())),
        },
    )
    .await
}

/// The record of a refused target in session.json: state down and the reason; no other field changes.
pub(super) fn mark_refused(record: &mut Object, reason: &str) {
    record.insert("state".into(), "down".into());
    record.insert("reason".into(), reason.into());
}

pub(super) fn down_entry(label: &str, name: &str, message: &str) -> Object {
    entry("target_down", label, name, message)
}

/// `{ event, kind, target, message }`.
pub(super) fn entry(event: &str, kind: &str, target: &str, message: &str) -> Object {
    let mut entry = Object::new();
    entry.insert("event".into(), event.into());
    entry.insert("kind".into(), kind.into());
    entry.insert("target".into(), target.into());
    entry.insert("message".into(), message.into());
    entry
}

fn write_file(file: &str, text: &str) -> Result<(), String> {
    paths::write_file_atomic(file, text.as_bytes(), || true).map(|_| ())
}

// What a reconnect may use for a secret: for the variables of the secrets of each selected target, and the saved
// password and the key file and kubeconfig from a source of each connection, the value that `held` gives, when it is
// not empty, by name.
pub(super) fn kept_values(targets: &[(Arc<dyn Kind>, Object)], held: &Env, connections: &[Object]) -> Env {
    let mut kept = Env::new();
    // A reference "env NAME" of credentials keeps the variable NAME, which is what it reads again.
    let mut keep = |reference: &str| {
        let name = reference.strip_prefix("env ").unwrap_or(reference);
        if let Some(value) = held.get(name).filter(|value| !value.is_empty()) {
            kept.insert(name.to_owned(), value.clone());
        }
    };
    for (kind, target) in targets {
        for name in &kind.secrets(target).env {
            keep(name);
        }
    }
    for way in connections {
        if let Some(name) = way.get("passwordEnv").and_then(Value::as_str) {
            keep(name);
        }
        for key in ["identityFile", "kubeconfig"] {
            if let Some(value) = way
                .get(key)
                .filter(|value| is_secret_ref(value))
                .and_then(Value::as_str)
            {
                keep(value);
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // test/start-units.test.js: keptValues.
    #[test]
    fn only_a_value_that_is_not_empty_is_kept_for_a_name_that_a_secret_of_a_target_or_a_route_has() {
        let kinds = ksp_kinds::all();
        let kind = |key: &str| kinds.shared(key).expect("a kind");
        let object = |value: Value| value.as_object().cloned().unwrap_or_default();
        let targets = vec![(
            kind("ssh"),
            object(json!({ "name": "web1", "host": "web1", "passwordEnv": "A_VALUE" })),
        )];
        let held: Env = [
            ("A_VALUE", "good-value"),
            ("B_VALUE", ""),
            ("C_VALUE", "of a route"),
            ("D_VALUE", "a key"),
            ("E_VALUE", "not named"),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
        let connections = [
            object(json!({ "host": "b1", "passwordEnv": "B_VALUE" })),
            object(json!({ "host": "b2", "passwordEnv": "env C_VALUE", "identityFile": "env D_VALUE" })),
        ];
        let kept = kept_values(&targets, &held, &connections);
        let names: Vec<&str> = kept.keys().map(String::as_str).collect();
        assert_eq!(names, ["A_VALUE", "C_VALUE", "D_VALUE"]);
        assert_eq!(kept["A_VALUE"], "good-value");
        assert!(kept_values(&[], &held, &[]).is_empty());
    }
}
