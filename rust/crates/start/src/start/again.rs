//! What a reconnect does with a slot (in src/start.js), behind `reconnect::Run`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use ksp_base::password_login::{Found, NotFound};
use ksp_base::server_change::server_moved;
use ksp_base::traits::{Boxed, Hook, LoginCtx, Store, StoreRead};
use ksp_base::{Object, traits::Kind};
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_secrets::vault_access::LOCKED_NO_TERMINAL;
use ksp_wire::control::Message;
use serde_json::Value;

use super::CALLS_OFF;
use super::opens::{OpenWith, opener, review_entry, review_text, server_of};
use super::output::lock;
use super::state::{Calls, Run, SlotState, entry, name_of};
use crate::open::{Lookup, OpenResult};
use crate::reconnect::{Done, Run as Reconnects};
use crate::routes::first_server_label;
use crate::screen_host::Reply;

// The message of the audit entry of a reconnect.
const REOPEN_WHY: &str = "the owner asked to connect this target again";
// The reason of a SKIPPED result when a step of a reconnect failed in a way that is not a failed open.
const RECONNECT_FAILED: &str = "the reconnect failed inside start";
// The reason of the result of a reconnect that a stop ended before or during its open.
const STOPPED_WHY: &str = "stopped";
// The reason of a reconnect that needs the passphrase of the store when start has no terminal to ask on.
const STORE_LOCKED_IN_START: &str = "the store is locked in the running start: stop start and start it again";
const REVIEW_NOT_RUNNING: &str = "review is off: the review service is not running";

/// The store as one reconnect uses it: each use that may unlock it is told first, and the text of a store that has no
/// terminal to ask at says what to do.
struct StoreOfReconnect {
    store: Arc<dyn Store>,
    before_use: Box<dyn Fn() + Send + Sync>,
}

fn locked_text(error: String) -> String {
    if error == LOCKED_NO_TERMINAL {
        STORE_LOCKED_IN_START.to_owned()
    } else {
        error
    }
}

impl Store for StoreOfReconnect {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        (self.before_use)();
        Box::pin(async move {
            match self.store.read(kind, name).await {
                StoreRead::Failed { error, damaged } => StoreRead::Failed {
                    error: locked_text(error),
                    damaged,
                },
                got => got,
            }
        })
    }

    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>> {
        (self.before_use)();
        Box::pin(async move { self.store.write(kind, name, value).await.map_err(locked_text) })
    }

    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>> {
        (self.before_use)();
        Box::pin(async move { self.store.item_path(kind, name).await.map_err(locked_text) })
    }
}

// The credentials of one reconnect, looked up fresh.
struct Credentials {
    sources: Arc<SecretSources>,
    /// The name of the target, or of the port.
    about: String,
    login: Option<LoginCtx>,
    /// Tells the command once to wait for the passphrase.
    tell: Arc<dyn Fn() + Send + Sync>,
    user_names: Vec<String>,
}

impl Credentials {
    fn lookup(&self) -> Lookup {
        let (sources, about) = (self.sources.clone(), self.about.clone());
        Arc::new(move |name: &str| {
            let (sources, name, about) = (sources.clone(), name.to_owned(), about.clone());
            Box::pin(async move { sources.lookup(&name, &about).await }) as Boxed<'static, _>
        })
    }

    fn done(self, run: &Run) {
        run.tell_secrets(self.sources.origins(&self.user_names));
        self.sources.clear();
    }
}

// The lookup and the way out of a route that a reconnect opens again.
struct Again {
    sources: Arc<SecretSources>,
    about: String,
    say: Box<dyn Fn(&str) + Send + Sync>,
}

impl ksp_kube::routes::Access for Again {
    fn lookup<'a>(&'a self, name: &'a str, _: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        Box::pin(self.sources.lookup(name, &self.about))
    }

    fn say(&self, line: &str, _: &str) {
        (self.say)(line);
    }
}

// The entry that a reconnect holds and has not closed yet, and the calls of the old entry.
struct Begun {
    at: usize,
    kind: Arc<dyn Kind>,
    target: Object,
    calls: Option<Calls>,
}

impl Run {
    fn credentials_of(self: &Arc<Self>, name: &str, send: &Reply) -> Option<Credentials> {
        let facts = self.facts.get()?;
        let told = Arc::new(AtomicBool::new(false));
        let tell: Arc<dyn Fn() + Send + Sync> = {
            let send = send.clone();
            Arc::new(move || {
                if !told.swap(true, Ordering::SeqCst) {
                    send(&Message::Wait);
                }
            })
        };
        let store: Arc<dyn Store> = Arc::new(StoreOfReconnect {
            store: facts.vault.clone(),
            before_use: {
                let (terminal, vault, tell) = (self.terminal.clone(), facts.vault.clone(), tell.clone());
                Box::new(move || {
                    if terminal.can_ask() && vault.needs_passphrase() {
                        tell();
                    }
                })
            },
        });
        facts.vault.forget_lock();
        let say: Hook = {
            let out = self.out.clone();
            Arc::new(move |line: &str| out.say(line))
        };
        let sources = Arc::new(SecretSources::new(Sources {
            held: lock(&self.kept).clone(),
            commands: super::opens::commands_of(&facts.inventory),
            command_env: facts.bare.clone(),
            vault: store.clone(),
            terminal: self.terminal.clone(),
            ask: false,
            label: facts.terminal_label.clone(),
            stop: Some(self.stopped()),
            say: Some(say),
            commands_on_terminal: false,
            refs: facts.inventory.references().to_vec(),
        }));
        let open_browser = self.open_browser.clone().unwrap_or_else(|| opener(facts.bare.clone()));
        let mut login = self.login_ctx(store, facts, open_browser);
        let send = send.clone();
        login.show_address = Some(Arc::new(move |address: &str| send(&Message::Login(address.to_owned()))));
        let user_names = lock(&self.user_names).iter().cloned().collect();
        Some(Credentials {
            sources,
            about: name.to_owned(),
            login: Some(login),
            tell,
            user_names,
        })
    }

    // A slot made skipped: as a target skipped at start.
    fn leave(&self, at: usize) {
        let key = {
            let mut slots = lock(&self.slots);
            let Some(slot) = slots.get_mut(at) else {
                return;
            };
            slot.state = SlotState::Skipped;
            slot.opened = None;
            slot.entry = None;
            slot.record = None;
            slot.item = None;
            slot.refusal = None;
            slot.key.clone()
        };
        lock(&self.calls).remove(&key);
        lock(&self.review_targets).remove(&key);
    }

    // The close of the entry that the slot holds, when there is one.
    async fn close_held(&self, at: usize) {
        let held = lock(&self.slots).get_mut(at).and_then(|slot| slot.opened.take());
        if let (Some(held), Some(facts)) = (held, self.facts.get()) {
            held.close(&facts.env).await;
        }
    }

    // One wait for the calls in flight: it ends once none runs or once the wait passed, and, when `stop_ends`, once a
    // stop is asked.
    async fn calls_end(&self, running: &ksp_agent::tools::Running, stop_ends: bool) {
        let until = Instant::now() + self.limits.call_wait;
        let mut stopped = self.stopped();
        while running.count() > 0 && !(stop_ends && self.is_stopping()) && Instant::now() < until {
            let left = until.saturating_duration_since(Instant::now());
            tokio::time::timeout(left, async {
                tokio::select! {
                    () = running.idle() => {}
                    _ = stopped.wait_for(|stopped| *stopped), if stop_ends => {}
                }
            })
            .await
            .ok();
        }
    }

    // The calls get the first wait, which a stop ends; before a stop, they are then cut. The second wait lets each one's
    // end be written, so that the old entry is closed after its calls.
    async fn end_calls(&self, calls: &Calls) {
        let Calls::Open { running, cut, .. } = calls else {
            return;
        };
        self.calls_end(running, true).await;
        if !self.is_stopping() {
            cut.send_replace(true);
        }
        self.calls_end(running, false).await;
    }

    fn begin_reconnect(&self, name: &str) -> Result<Begun, String> {
        let (at, kind, target, key, entry_held) = {
            let mut slots = lock(&self.slots);
            let found = slots.iter_mut().enumerate().find(|(_, slot)| slot.name() == name);
            let Some((at, slot)) = found else {
                return Err(format!("{name} is not part of the running session"));
            };
            if slot.state == SlotState::Connecting {
                return Err(format!("{name} is being connected again already"));
            }
            let held = slot.opened.is_some();
            slot.state = SlotState::Connecting;
            // A health check of the old entry that is still running drops its result, and its probe is ended.
            slot.generation += 1;
            if let Some(item) = &slot.item {
                item.cut.send_replace(true);
            }
            // The refusal of the old entry is retired: a refusal of it that comes later does nothing.
            if held && let Some(refusal) = &slot.refusal {
                refusal.retired.store(true, Ordering::SeqCst);
            }
            (at, slot.kind.clone(), slot.target.clone(), slot.key.clone(), held)
        };
        let _ = entry_held;
        self.reconnect_line(entry("target_reconnect", kind.names().label, name, REOPEN_WHY));
        lock(&self.review_targets).remove(&key);
        let mut calls = lock(&self.calls);
        let old = calls.remove(&key);
        // A new call to a brokered target is refused at once while it is connecting.
        if kind.brokered() {
            calls.insert(key, Calls::Connecting);
        }
        Ok(Begun {
            at,
            kind,
            target,
            calls: old,
        })
    }

    // The review of a target that a reconnect opened. Its key is never looked up again.
    fn review_again(&self, key: &str, label: &str, target: &Object) -> Option<Object> {
        if !target.get("review").is_some_and(ksp_base::js::is_truthy) {
            return None;
        }
        let facts = self.facts.get()?;
        let name = name_of(target);
        if !self.review_runs.load(Ordering::SeqCst) {
            return Some(entry("target_warn", label, name, REVIEW_NOT_RUNNING));
        }
        let (reviewer, accept) = review_text(target);
        let reviewers = facts.inventory.targets().get("reviewers");
        let found = reviewers
            .and_then(|all| all.get(&reviewer))
            .cloned()
            .unwrap_or(Value::Null);
        let mut secret = None;
        if found.get("keyEnv").and_then(Value::as_str).is_some() {
            let Some(Ok(value)) = lock(&self.reviewer_keys).get(&reviewer).cloned() else {
                let text = format!("review is off: the running start holds no key of the reviewer {reviewer}");
                return Some(entry("target_warn", label, name, &text));
            };
            secret = Some(value);
        }
        lock(&self.review_targets).insert(key.to_owned(), review_entry(target, &found, secret));
        let text = format!("reviewer {reviewer}, accepts {accept}");
        Some(entry("target_review", label, name, &text))
    }

    // The new entry of the slot gets its review, its record and its health item before anything else is awaited, then
    // its calls entry, and the slot is open. Gives the result: the last WARN, else UP.
    fn opened_again(self: &Arc<Self>, at: usize, warn: Option<String>, moved: Option<String>) -> String {
        let Some(facts) = self.facts.get() else {
            return "UP".to_owned();
        };
        // The review and the record ask the kind and can write lines: made before the slot is locked.
        let found = lock(&self.slots).get(at).map(|slot| {
            (
                slot.kind.clone(),
                slot.key.clone(),
                slot.target.clone(),
                super::Recorded::of(slot),
            )
        });
        let Some((kind, key, target, recorded)) = found else {
            return "UP".to_owned();
        };
        let label = kind.names().label;
        let brokered = kind.brokered();
        let every = recorded.as_ref().map(|of| of.kind.probe_every(&of.opened));
        let review = self.review_again(&key, label, &target);
        let reviewed = lock(&self.review_targets).contains_key(&key);
        let record = recorded.map(|of| super::record_of(facts, &of, reviewed));
        if let Some(slot) = lock(&self.slots).get_mut(at) {
            slot.record = record;
            // A refusal that came while the record was made.
            let refused = slot.refusal.as_ref().and_then(|refusal| refusal.reason());
            if let (Some(record), Some(reason)) = (&mut slot.record, refused) {
                super::state::mark_refused(record, &reason);
            }
            if let Some(every) = every {
                Run::health_item(slot, every);
            }
            if brokered && let Some(call) = Run::call_entry(slot) {
                lock(&self.calls).insert(key.clone(), call);
            }
            slot.state = SlotState::Open;
        }
        self.start_probe(at);
        // Each WARN text of the open, in the order written, and whether it can be the result.
        let mut written: Vec<(String, bool)> = Vec::new();
        written.extend(warn.map(|warn| (warn, true)));
        written.extend(moved.map(|moved| (moved, false)));
        if let Some(review) = review {
            let warned = review.get("event").and_then(Value::as_str) == Some("target_warn");
            let message = review
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            self.reconnect_line(review);
            if warned {
                written.push((message, true));
            }
        }
        if brokered && self.calls_off.load(Ordering::SeqCst) {
            self.reconnect_line(entry("target_warn", label, name_of(&target), CALLS_OFF));
            written.push((CALLS_OFF.to_owned(), true));
        }
        let mut slots = lock(&self.slots);
        let Some(slot) = slots.get_mut(at) else {
            return "UP".to_owned();
        };
        slot.warnings = written
            .iter()
            .filter(|line| line.1)
            .map(|line| line.0.clone())
            .collect();
        let result = written.iter().rposition(|line| line.1);
        slot.earlier = written
            .iter()
            .enumerate()
            .filter(|(at, _)| Some(*at) != result)
            .map(|(_, line)| line.0.clone())
            .collect();
        slot.warnings
            .last()
            .map_or_else(|| "UP".to_owned(), |warn| format!("WARN {warn}"))
    }

    // The open of the target again, with fresh credentials, all of it inside ctrl_c_cancels: a Ctrl-C at a question
    // cancels only that question, and a stop ends it at once.
    async fn open_fresh(self: &Arc<Self>, begun: &Begun, send: &Reply) -> OpenResult {
        let name = name_of(&begun.target).to_owned();
        let (Some(facts), Some(masters)) = (self.facts.get(), self.masters.get()) else {
            return OpenResult::Late;
        };
        let Some(mut fresh) = self.credentials_of(&name, send) else {
            return OpenResult::Late;
        };
        let Some(login) = fresh.login.take() else {
            return OpenResult::Late;
        };
        let route = facts
            .routes
            .iter()
            .find(|(key, _)| *key == format!("{}:{name}", begun.kind.names().key))
            .map(|(key, route)| (first_server_label(key), route.clone()));
        let stop = self.stopped();
        let tell = fresh.tell.clone();
        let result = Arc::new(Mutex::new(OpenResult::Late));
        let work = {
            let (run, result, stop) = (self.clone(), result.clone(), stop.clone());
            let (kind, lookup, sources, about) = (
                begun.kind.clone(),
                fresh.lookup(),
                fresh.sources.clone(),
                fresh.about.clone(),
            );
            let (at, say) = (begun.at, run.out.say_about(kind.names().label, &name));
            Box::pin(async move {
                if let Some((label, route)) = route {
                    let quiet = Arc::downgrade(&run);
                    let access = Arc::new(Again {
                        sources,
                        about,
                        say: Box::new(move |line: &str| {
                            if quiet.upgrade().is_some_and(|run| !run.is_stopping()) {
                                say(line, false);
                            }
                        }),
                    });
                    let again = ksp_kube::routes::Again {
                        access,
                        name: Some(label),
                    };
                    masters.open_again(&route, Some(stop), Some(again)).await;
                }
                if run.is_stopping() {
                    return;
                }
                // Another project may have taken a port since the start began.
                let ports = kind.ports(&[]).and_then(|_| {
                    let env = &run.facts.get()?.env;
                    let others = ksp_inventory::projects::other_inventories(env).ok()?;
                    ksp_inventory::projects::used_ports(env, &others, &run.kinds).ok()
                });
                let with = OpenWith {
                    lookup,
                    login,
                    reconnect: true,
                    ports: ports.map(Arc::new),
                };
                let opened = run.open_slot(at, with).await;
                *lock(&result) = opened;
            }) as Boxed<'_, ()>
        };
        self.terminal
            .ctrl_c_cancels(Some(stop), Some(Arc::new(move || tell())), work)
            .await;
        fresh.done(self);
        std::mem::replace(&mut *lock(&result), OpenResult::Late)
    }

    async fn open_again(self: &Arc<Self>, begun: &Begun, send: &Reply) -> String {
        let at = begun.at;
        let open = match self.open_fresh(begun, send).await {
            OpenResult::Open(open) => open,
            OpenResult::Skipped { message, .. } => {
                self.leave(at);
                return format!("SKIPPED {message}");
            }
            OpenResult::Late => {
                self.leave(at);
                return format!("SKIPPED {STOPPED_WHY}");
            }
        };
        let warn = open.warn().map(str::to_owned);
        let server = server_of(&*begun.kind, &begun.target, open.secrets());
        let (reason, before) = {
            let mut slots = lock(&self.slots);
            let Some(slot) = slots.get_mut(at) else {
                return format!("SKIPPED {RECONNECT_FAILED}");
            };
            slot.opened = Some(*open);
            (slot.refusal.as_ref().and_then(|r| r.reason()), slot.server.clone())
        };
        let label = begun.kind.names().label;
        let name = name_of(&begun.target);
        // The server refused the credential during the open: the reconnect failed, and no DOWN line is said.
        if let Some(reason) = reason {
            if let Some(refusal) = lock(&self.slots).get(at).and_then(|slot| slot.refusal.clone()) {
                refusal.retired.store(true, Ordering::SeqCst);
            }
            self.close_held(at).await;
            self.leave(at);
            self.reconnect_line(entry("target_skipped", label, name, &reason));
            return format!("SKIPPED {reason}");
        }
        // The server of a string is compared with the one of the last open left open.
        let uri_env = begun.target.get("uriEnv").and_then(Value::as_str);
        let moved = uri_env.and_then(|uri| server_moved(uri, before.as_deref(), server.as_deref()));
        if let Some(slot) = lock(&self.slots).get_mut(at) {
            slot.server = server;
        }
        if let Some(moved) = &moved {
            self.reconnect_line(entry("target_warn", label, name, moved));
        }
        self.opened_again(at, warn, moved)
    }

    // The steps of one reconnect; an error is a step that failed in a way that is not a failed open.
    async fn steps(self: &Arc<Self>, begun: &Begun, send: &Reply, unended: &mut bool) -> Result<String, String> {
        self.write_session_files(&[])?;
        if let Some(calls) = &begun.calls {
            self.end_calls(calls).await;
        }
        *unended = false;
        let name = name_of(&begun.target).to_owned();
        // A cluster ends the proxy of its forwards first, and opens it again once it is open again.
        let forwarded = begun.kind.names().key == "kubernetes"
            && match self.masters.get() {
                Some(masters) => masters.close_cluster(&name).await,
                None => false,
            };
        self.close_held(begun.at).await;
        if self.is_stopping() {
            // Nothing is opened, and nothing stays open.
            self.leave(begun.at);
            return Ok(format!("SKIPPED {STOPPED_WHY}"));
        }
        let mut said = self.open_again(begun, send).await;
        let open = lock(&self.slots)
            .get(begun.at)
            .is_some_and(|slot| slot.state == SlotState::Open);
        if forwarded && open {
            said = self.forwards_again(begun.at, &name, said, send).await;
        }
        self.write_session_files(std::slice::from_ref(&begun.kind))?;
        Ok(said)
    }

    // The proxy of the forwards needs a kubeconfig from a source looked up again, as the target just did.
    async fn forwards_again(self: &Arc<Self>, at: usize, name: &str, said: String, send: &Reply) -> String {
        let (Some(masters), Some(mut fresh)) = (self.masters.get(), self.credentials_of(name, send)) else {
            return said;
        };
        fresh.login = None;
        let stop = self.stopped();
        let tell = fresh.tell.clone();
        let opened = Arc::new(Mutex::new(None));
        let work = {
            let (masters, opened, stop) = (masters.clone(), opened.clone(), stop.clone());
            let access = Arc::new(Again {
                sources: fresh.sources.clone(),
                about: name.to_owned(),
                say: Box::new(|_| {}),
            });
            let host = format!("{}{name}", ksp_base::checks::CLUSTER_HOST);
            let mut route = Object::new();
            route.insert("host".into(), host.into());
            Box::pin(async move {
                let again = ksp_kube::routes::Again { access, name: None };
                let got = masters.open_again(&route, Some(stop), Some(again)).await;
                *lock(&opened) = Some(got);
            }) as Boxed<'_, ()>
        };
        self.terminal
            .ctrl_c_cancels(Some(stop), Some(Arc::new(move || tell())), work)
            .await;
        fresh.sources.clear();
        let error = lock(&opened).take().and_then(|opened| opened.error);
        match lock(&self.slots).get_mut(at) {
            Some(slot) => ksp_kube::routes::forwards_again(&mut slot.earlier, &said, error.as_deref()),
            None => said,
        }
    }

    // A step failed: the calls of the old entry are ended first, then the entry held is closed, and the slot is skipped.
    // The text of the error goes nowhere: it can hold a path or a part of a value.
    async fn failed_inside(self: &Arc<Self>, begun: &Begun, unended: bool) -> String {
        if unended && let Some(calls) = &begun.calls {
            self.end_calls(calls).await;
        }
        self.close_held(begun.at).await;
        if let Some(refusal) = lock(&self.slots).get(begun.at).and_then(|slot| slot.refusal.clone()) {
            refusal.retired.store(true, Ordering::SeqCst);
        }
        self.leave(begun.at);
        let name = name_of(&begun.target);
        self.reconnect_line(entry(
            "target_skipped",
            begun.kind.names().label,
            name,
            RECONNECT_FAILED,
        ));
        // The record again, with the files of the kind, or without them when that write fails too.
        let kinds = std::slice::from_ref(&begun.kind);
        let written = super::state::caught(async { self.write_session_files(kinds) }).await;
        if !matches!(written, Ok(Ok(()))) {
            self.write_session_files(&[]).ok();
        }
        format!("SKIPPED {RECONNECT_FAILED}")
    }

    async fn reconnect_target(self: Arc<Self>, begun: Begun, send: Reply) -> Done {
        let mut unended = true;
        // A step that fails or panics: its text goes nowhere.
        let said = match super::state::caught(Box::pin(self.steps(&begun, &send, &mut unended))).await {
            Ok(Ok(said)) => said,
            Ok(Err(_)) | Err(_) => self.failed_inside(&begun, unended).await,
        };
        let (open, earlier) = match lock(&self.slots).get(begun.at) {
            Some(slot) if slot.state == SlotState::Open => (true, slot.earlier.clone()),
            _ => (false, Vec::new()),
        };
        Done {
            label: begun.kind.names().label.to_owned(),
            said,
            earlier,
            open,
        }
    }

    // The route of a port with passwordEnv looks its value up as a target does at a reconnect.
    async fn reconnect_port(self: Arc<Self>, name: String, send: Reply) -> Vec<Message> {
        let failed = vec![Message::End(false)];
        let Some(owners) = self.owners.get().cloned() else {
            return failed;
        };
        let Some(mut fresh) = self.credentials_of(&name, &send) else {
            return failed;
        };
        fresh.login = None;
        let stop = self.stopped();
        let tell = fresh.tell.clone();
        let answer = Arc::new(Mutex::new(failed));
        let work = {
            let (answer, stop, name) = (answer.clone(), stop.clone(), name.clone());
            let refused = send.clone();
            let access = Arc::new(Again {
                sources: fresh.sources.clone(),
                about: name.clone(),
                say: Box::new(move |text: &str| {
                    refused(&Message::Error(text.to_owned()));
                }),
            });
            Box::pin(async move {
                let again = ksp_kube::routes::Again {
                    access,
                    name: Some(first_server_label(&format!("portforward:{name}"))),
                };
                let got = owners.reconnect(&name, stop, Some(again)).await;
                *lock(&answer) = got;
            }) as Boxed<'_, ()>
        };
        self.terminal
            .ctrl_c_cancels(Some(stop), Some(Arc::new(move || tell())), work)
            .await;
        fresh.done(&self);
        if let Err(error) = self.write_session_files(&[]) {
            self.out.say(&error);
        }
        std::mem::take(&mut *lock(&answer))
    }
}

/// The run as a reconnect needs it. It holds the run by `Weak`.
pub(super) struct Adapter {
    pub run: Weak<Run>,
    /// `host.everyReady`: in `start_many` a reconnect begins only once every session is ready.
    pub every_ready: Option<tokio::sync::watch::Receiver<bool>>,
}

impl Reconnects for Adapter {
    fn stopping(&self) -> bool {
        self.run.upgrade().is_none_or(|run| run.is_stopping())
    }

    fn ready(&self) -> Boxed<'_, bool> {
        Box::pin(async move {
            let Some(run) = self.run.upgrade() else {
                return false;
            };
            if let Some(mut ready) = self.every_ready.clone() {
                let mut stopped = run.stopped();
                tokio::select! {
                    _ = ready.wait_for(|ready| *ready) => {}
                    _ = stopped.wait_for(|stopped| *stopped) => {}
                }
                return !run.is_stopping();
            }
            true
        })
    }

    fn port(&self, name: &str, send: Reply) -> Option<Boxed<'static, Vec<Message>>> {
        let run = self.run.upgrade()?;
        if !run.owners.get().is_some_and(|owners| owners.has(name)) {
            return None;
        }
        Some(Box::pin(run.reconnect_port(name.to_owned(), send)))
    }

    fn target(&self, name: &str, send: Reply) -> Result<Boxed<'static, Done>, String> {
        let Some(run) = self.run.upgrade() else {
            return Err(format!("{name} is not part of the running session"));
        };
        let begun = run.begin_reconnect(name)?;
        Ok(Box::pin(run.reconnect_target(begun, send)))
    }
}
