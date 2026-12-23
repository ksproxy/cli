//! test/fixtures/kind-again.js: a test-only brokered kind for the tests of reconnect, with the switches that
//! test/reconnect-start.test.js adds to it. The control never holds a value of a secret: names, nonces and lengths.

#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::{Checked, check_allow, check_review};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, CloseLimit, Decided, Detail, Hook, Kind, Names, OpenCtx, OpenFailed, Opened, Performed,
    RecordCtx, Say, Secrets, SessionFile, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use tokio::sync::watch;

pub const FAULT: &str = "fault-text-7731 at /made/up/place";
pub const TOKEN_REFUSED: &str = "the server refused the token";
/// The longest a hold waits, so that a test that forgets to release leaves nothing running.
const WAIT: Duration = Duration::from_secs(60);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A name and the nonce of a live object.
pub type Seen = (String, String);

/// A gate that holds whoever waits at it until it is let.
pub struct Gate(watch::Sender<(u64, bool)>);

impl Default for Gate {
    fn default() -> Gate {
        Gate(watch::Sender::new((0, false)))
    }
}

impl Gate {
    /// Lets every one that waits go on, with this answer; one that has not begun to wait is not remembered.
    pub fn let_go(&self, answer: bool) {
        self.0.send_modify(|state| *state = (state.0 + 1, answer));
    }

    pub fn waiting(&self) -> usize {
        self.0.receiver_count()
    }

    /// The answer of the next `let_go`; true also when the time ran out.
    pub async fn wait(&self) -> bool {
        let mut gate = self.0.subscribe();
        let seen = gate.borrow().0;
        match tokio::time::timeout(WAIT, gate.wait_for(|state| state.0 != seen)).await {
            Ok(Ok(state)) => state.1,
            _ => true,
        }
    }
}

pub struct Control {
    pub opened: Mutex<Vec<Seen>>,
    pub closed: Mutex<Vec<Seen>>,
    pub probes: Mutex<Vec<Seen>>,
    pub calls: Mutex<Vec<Seen>>,
    pub cut_calls: Mutex<Vec<String>>,
    pub aborted: Mutex<Vec<String>>,
    pub secret_lengths: Mutex<Vec<(String, usize)>>,
    /// The names whose next open waits for the gate `open` or its stop.
    pub slow: Mutex<BTreeSet<String>>,
    /// The value of the token that a target with `needs` accepts.
    pub good: Mutex<String>,
    pub probe: Mutex<String>,
    pub hold_probes: Mutex<bool>,
    pub hold_calls: Mutex<bool>,
    pub open: Gate,
    pub probes_gate: Gate,
    pub calls_gate: Gate,
    // The switches of test/reconnect-start.test.js.
    /// `open`, `record`, `close`, `refuse`, `deaf`, `sayLate`, `throwLate`, `slowClose`, `long`, `deafCall` are taken
    /// once; `files` and `closeAlways` stay while they are set.
    pub faults: Mutex<BTreeSet<&'static str>>,
    /// The WARN of the next open of a name.
    pub warnings: Mutex<HashMap<String, String>>,
    pub told: Mutex<HashMap<String, Hook>>,
    /// The stop of each open of a name.
    pub stops: Mutex<HashMap<String, Vec<ksp_base::traits::Stop>>>,
    /// What `session_files` was given: the names, and the nonce of a1.
    pub files_seen: Mutex<Vec<(Vec<String>, Option<String>)>>,
    /// In order, each call that ended and each close.
    pub events: Mutex<Vec<(&'static str, String)>>,
    pub late_open: Gate,
    pub late_close: Gate,
}

impl Default for Control {
    fn default() -> Control {
        Control {
            opened: Mutex::default(),
            closed: Mutex::default(),
            probes: Mutex::default(),
            calls: Mutex::default(),
            cut_calls: Mutex::default(),
            aborted: Mutex::default(),
            secret_lengths: Mutex::default(),
            slow: Mutex::default(),
            good: Mutex::new("good-value".into()),
            probe: Mutex::new("up".into()),
            hold_probes: Mutex::default(),
            hold_calls: Mutex::default(),
            open: Gate::default(),
            probes_gate: Gate::default(),
            calls_gate: Gate::default(),
            faults: Mutex::default(),
            warnings: Mutex::default(),
            told: Mutex::default(),
            stops: Mutex::default(),
            files_seen: Mutex::default(),
            events: Mutex::default(),
            late_open: Gate::default(),
            late_close: Gate::default(),
        }
    }
}

impl Control {
    pub fn fault(&self, what: &'static str) {
        lock(&self.faults).insert(what);
    }

    fn take(&self, what: &str) -> bool {
        lock(&self.faults).remove(what)
    }

    fn has(&self, what: &str) -> bool {
        lock(&self.faults).contains(what)
    }

    fn throw_once(&self, step: &str) {
        if self.take(step) {
            panic!("{FAULT}");
        }
    }

    /// The nonce of the live object that was last opened under this name.
    pub fn nonce(&self, name: &str) -> String {
        let opened = lock(&self.opened);
        let found = opened.iter().rev().find(|o| o.0 == name);
        found.expect("an opened target").1.clone()
    }

    pub fn names(list: &Mutex<Vec<Seen>>) -> Vec<String> {
        lock(list).iter().map(|o| o.0.clone()).collect()
    }
}

struct Live {
    nonce: String,
}

fn nonce_of(opened: &Opened) -> String {
    let held = opened.held.as_deref().expect("a live object");
    held.downcast_ref::<Live>().expect("a live object").nonce.clone()
}

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

pub struct AgainKind {
    pub names: &'static Names,
    pub tool: &'static Tool,
    pub control: Arc<Control>,
    /// A second variable that each target of the kind asks for.
    pub also: Option<&'static str>,
}

/// The kind with the key `agn` (`againKind('agn')`).
pub fn agn(control: Arc<Control>) -> AgainKind {
    AgainKind {
        names: &Names {
            key: "agn",
            flag: None,
            label: "agn",
            word: "agn",
            noun: "agn target",
            count_noun: "agn target(s)",
        },
        tool: &Tool {
            name: "agn_call",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        },
        control,
        also: None,
    }
}

/// `agt`: the same kind with the second secret name `AGN_OTHER_TOKEN`, besides `tokenEnv`.
pub fn agt(control: Arc<Control>) -> AgainKind {
    AgainKind {
        names: &Names {
            key: "agt",
            flag: None,
            label: "agt",
            word: "agt",
            noun: "agt target",
            count_noun: "agt target(s)",
        },
        tool: &Tool {
            name: "agt_call",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        },
        control,
        also: Some("AGN_OTHER_TOKEN"),
    }
}

impl Kind for AgainKind {
    fn names(&self) -> &'static Names {
        self.names
    }
    fn tool(&self) -> &'static Tool {
        self.tool
    }
    fn definition(&self) -> Value {
        json!({"name": self.tool.name, "description": "Reach a live test object.", "inputSchema": {"type": "object",
            "required": ["target", "command"], "additionalProperties": false, "properties": {
            "target": {"type": "string"}, "command": {"type": "string"},
            "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 600, "default": 60}}}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- reach a live test object."
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), self.names.key.into());
        target.entry("description").or_insert_with(|| "".into());
        let allow = check_allow(entry, place, true, false)?;
        target.extend(check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: target
                .get("tokenEnv")
                .map(js::to_text)
                .into_iter()
                .chain(self.also.map(str::to_owned))
                .collect(),
            ..Secrets::default()
        }
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        "a live object".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let control = &self.control;
            let name = text(target, "name");
            if let Some(hook) = &ctx.on_refused {
                lock(&control.told).insert(name.clone(), hook.clone());
            }
            lock(&control.stops)
                .entry(name.clone())
                .or_default()
                .push(ctx.stop.clone());
            control.throw_once("open");
            if control.take("long") {
                return Err(OpenFailed::from("x".repeat(5000)));
            }
            if control.take("deaf") {
                // Deaf to its stop: it ends only when the gate lets it.
                let go = control.late_open.wait().await;
                if control.take("sayLate") {
                    let say: &Say = &ctx.say;
                    say("a late word of the kind", false);
                }
                control.throw_once("throwLate");
                if !go {
                    return Err(OpenFailed::from("the late open failed".to_owned()));
                }
            }
            let slow = lock(&control.slow).remove(&name);
            if slow {
                let mut stop = ctx.stop.clone();
                tokio::select! {
                    _ = control.open.wait() => {}
                    _ = stop.wait_for(|stop| *stop) => {
                        lock(&control.aborted).push(name);
                        return Err(OpenFailed::from("stopped".to_owned()));
                    }
                }
            }
            let env = text(target, "tokenEnv");
            let secret = ctx.secrets.get(&env).map(String::as_str);
            if let Some(value) = secret {
                lock(&control.secret_lengths).push((name.clone(), value.len()));
            }
            if target.get("needs") == Some(&Value::Bool(true)) && secret != Some(lock(&control.good).as_str()) {
                return Err(OpenFailed::from("the token was refused".to_owned()));
            }
            let nonce = ksp_base::paths::random_hex(16).expect("random");
            lock(&control.opened).push((name.clone(), nonce.clone()));
            if control.take("refuse")
                && let Some(hook) = &ctx.on_refused
            {
                hook(TOKEN_REFUSED);
            }
            Ok(Opened {
                target: target.clone(),
                held: Some(Arc::new(Live { nonce })),
                warn: lock(&control.warnings).get(&name).cloned(),
                ..Opened::default()
            })
        })
    }
    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "agnCloseMs",
            limit: Duration::from_secs(5),
        })
    }
    fn close<'a>(&'a self, opened: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        let control = &self.control;
        if control.has("closeAlways") {
            panic!("{FAULT}");
        }
        control.throw_once("close");
        let slow = control.take("slowClose");
        Box::pin(async move {
            if slow {
                control.late_close.wait().await;
            }
            let name = text(&opened.target, "name");
            lock(&control.events).push(("close", name.clone()));
            lock(&control.closed).push((name, nonce_of(opened)));
        })
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        self.control.throw_once("record");
        let mut record = Object::new();
        record.insert("kind".into(), self.names.key.into());
        for key in ["name", "description", "allow"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        record
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        format!("agn target is {state}")
    }
    fn back_message(&self) -> &'static str {
        "the live object is back"
    }
    fn session_files(&self, opened: &[&Opened], _: &Env) -> Vec<SessionFile> {
        if self.control.has("files") {
            panic!("{FAULT}");
        }
        let names: Vec<String> = opened.iter().map(|o| text(&o.target, "name")).collect();
        let a1 = opened
            .iter()
            .find(|o| text(&o.target, "name") == "a1")
            .map(|o| nonce_of(o));
        lock(&self.control.files_seen).push((names.clone(), a1));
        if names.is_empty() {
            return Vec::new();
        }
        vec![SessionFile {
            name: "agn-targets.txt".to_owned(),
            text: format!("{}\n", names.join("\n")),
        }]
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let allow = target.get("allow").map(Allow::read).and_then(Result::ok);
        let ruled = decide(&words, &allow.unwrap_or_else(|| Allow::Rules(Vec::new())));
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        _: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let control = &self.control;
            let (name, nonce) = (text(target, "name"), nonce_of(ctx.opened));
            lock(&control.calls).push((name.clone(), nonce.clone()));
            if let Some(value) = ctx.secrets.get(&text(target, "tokenEnv")) {
                lock(&control.secret_lengths).push((name.clone(), value.len()));
            }
            let held = *lock(&control.hold_calls);
            if held {
                // With `deafCall` the call does not see its stop, so neither the cut nor a stop ends its wait.
                let mut stop = ctx.stop.clone();
                let deaf = control.has("deafCall");
                tokio::select! {
                    _ = control.calls_gate.wait() => {}
                    _ = stop.wait_for(|stop| *stop), if !deaf => {
                        lock(&control.cut_calls).push(name);
                        return Ok(Performed {
                            timed_out: true,
                            ..Performed::default()
                        });
                    }
                }
            }
            lock(&control.events).push(("call", name.clone()));
            Ok(Performed {
                exit_code: Some(0),
                stdout: format!("{name} reached {nonce}\n"),
                ..Performed::default()
            })
        })
    }
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        let seen = (text(target, "name"), nonce_of(ctx.opened));
        lock(&self.control.probes).push(seen);
        Box::pin(async move {
            let held = *lock(&self.control.hold_probes);
            if held {
                self.control.probes_gate.wait().await;
            }
            Some(lock(&self.control.probe).clone())
        })
    }
    fn agent_section(&self, target: &Object) -> String {
        format!(
            "### {} target `{}`\n- Tool: `{}`",
            self.names.key,
            text(target, "name"),
            self.tool.name
        )
    }
}
