//! test/fixtures/kind-again.js with what test/reconnect-start.test.js adds to it: a brokered test kind with a token that
//! open may refuse, an open, a probe and a call that can be made to wait, and a close.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::Checked;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, CloseLimit, Decided, Detail, Hook, Kind, Names, OpenCtx, OpenFailed, Opened, Performed,
    RecordCtx, Secrets, SessionFile, Stop, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use tokio::sync::watch;

pub const REFUSED: &str = "the server refused the token";

#[derive(Default)]
pub struct State {
    pub opened: Vec<(String, String)>,
    pub closed: Vec<(String, String)>,
    pub probes: Vec<(String, String)>,
    pub calls: Vec<(String, String)>,
    pub cut_calls: Vec<String>,
    pub aborted: Vec<String>,
    /// The targets whose next open waits for `let_open` or its stop.
    pub slow: BTreeSet<String>,
    /// The value of the token that a target with `needs` accepts.
    pub good: String,
    pub probe_down: bool,
    /// Faults of the next open or close: "open", "long", "deaf", "refuse", "slowClose"; "deafCall" while it is there.
    pub faults: BTreeSet<&'static str>,
    pub warnings: BTreeMap<String, String>,
    /// `ctx.onRefused` of the last open of each target.
    pub told: BTreeMap<String, Hook>,
    /// The stop of each open of each target.
    pub stops: BTreeMap<String, Vec<Stop>>,
    /// Each call that ended and each close, in order.
    pub events: Vec<String>,
    /// The names that each `session_files` was given.
    pub files_seen: Vec<Vec<String>>,
}

pub struct Control {
    state: Mutex<State>,
    /// Counts up at each release.
    pub open: watch::Sender<u32>,
    pub probes: watch::Sender<u32>,
    pub calls: watch::Sender<u32>,
    pub close: watch::Sender<u32>,
    /// What a deaf open is let go with.
    pub deaf: watch::Sender<Option<bool>>,
    hold_probes: std::sync::atomic::AtomicBool,
    hold_calls: std::sync::atomic::AtomicBool,
}

impl Default for Control {
    fn default() -> Control {
        Control {
            state: Mutex::new(State {
                good: "good-value".to_owned(),
                ..State::default()
            }),
            open: watch::Sender::new(0),
            probes: watch::Sender::new(0),
            calls: watch::Sender::new(0),
            close: watch::Sender::new(0),
            deaf: watch::Sender::new(None),
            hold_probes: false.into(),
            hold_calls: false.into(),
        }
    }
}

const WAIT: Duration = Duration::from_secs(20);

// Waits for the next release, the stop, or 20 s. True: the stop ended it.
async fn wait_in(mut gate: watch::Receiver<u32>, stop: Option<Stop>) -> bool {
    let stopped = async {
        match stop {
            Some(mut stop) => {
                let _ = stop.wait_for(|stop| *stop).await;
            }
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        biased;
        () = stopped => true,
        _ = gate.changed() => false,
        () = tokio::time::sleep(WAIT) => false,
    }
}

impl Control {
    pub fn get(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn let_open(&self) {
        self.open.send_modify(|n| *n += 1);
    }
    pub fn hold_calls(&self, hold: bool) {
        self.hold_calls.store(hold, std::sync::atomic::Ordering::SeqCst);
        if !hold {
            self.calls.send_modify(|n| *n += 1);
        }
    }
    pub fn hold_probes(&self, hold: bool) {
        self.hold_probes.store(hold, std::sync::atomic::Ordering::SeqCst);
        if !hold {
            self.probes.send_modify(|n| *n += 1);
        }
    }
    pub fn nonces(&self, name: &str) -> Vec<String> {
        self.get()
            .opened
            .iter()
            .filter(|o| o.0 == name)
            .map(|o| o.1.clone())
            .collect()
    }
    pub fn closed_of(&self, name: &str) -> Vec<String> {
        self.get()
            .closed
            .iter()
            .filter(|o| o.0 == name)
            .map(|o| o.1.clone())
            .collect()
    }
    pub fn probes_of(&self, name: &str, nonce: Option<&str>) -> usize {
        let state = self.get();
        state
            .probes
            .iter()
            .filter(|p| p.0 == name && nonce.is_none_or(|n| p.1 == n))
            .count()
    }
}

pub struct Again(pub Arc<Control>);

struct Live(String);

fn nonce_of(opened: &Opened) -> String {
    let held = opened.held.as_deref().expect("a live object");
    held.downcast_ref::<Live>().expect("a live object").0.clone()
}

fn name_of(target: &Object) -> String {
    target.get("name").map(js::to_text).unwrap_or_default()
}

impl Kind for Again {
    fn names(&self) -> &'static Names {
        &Names {
            key: "agn",
            flag: None,
            label: "agn",
            word: "agn",
            noun: "agn target",
            count_noun: "agn target(s)",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "agn_call",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }
    fn definition(&self) -> Value {
        json!({"name": "agn_call", "description": "x", "inputSchema": {"type": "object", "required": ["target", "command"],
            "additionalProperties": false, "properties": {"target": {"type": "string"}, "command": {"type": "string"},
            "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 600, "default": 60}}}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- agn"
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), "agn".into());
        target.entry("description").or_insert_with(|| "".into());
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: target.get("tokenEnv").map(js::to_text).into_iter().collect(),
            ..Secrets::default()
        }
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        "a live object".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let control = &self.0;
            let name = name_of(target);
            let (slow, deaf, failed) = {
                let mut state = control.get();
                if let Some(told) = &ctx.on_refused {
                    state.told.insert(name.clone(), told.clone());
                }
                state.stops.entry(name.clone()).or_default().push(ctx.stop.clone());
                let failed = if state.faults.remove("open") {
                    Some("fault-text-7731 at /made/up/place".to_owned())
                } else if state.faults.remove("long") {
                    Some("x".repeat(5000))
                } else {
                    None
                };
                (
                    state.slow.contains(&name),
                    failed.is_none() && state.faults.remove("deaf"),
                    failed,
                )
            };
            if let Some(failed) = failed {
                return Err(OpenFailed::from(failed));
            }
            if deaf {
                let mut gate = control.deaf.subscribe();
                let go = tokio::time::timeout(WAIT, gate.wait_for(Option::is_some)).await;
                if !go.ok().and_then(Result::ok).and_then(|go| *go).unwrap_or(false) {
                    return Err(OpenFailed::from("the late open failed".to_owned()));
                }
            }
            if slow {
                let gate = control.open.subscribe();
                control.get().slow.remove(&name);
                if wait_in(gate, Some(ctx.stop.clone())).await {
                    control.get().aborted.push(name);
                    return Err(OpenFailed::from("stopped".to_owned()));
                }
            }
            let nonce = {
                let mut state = control.get();
                let token = target
                    .get("tokenEnv")
                    .map(js::to_text)
                    .and_then(|v| ctx.secrets.get(&v).cloned());
                if target.get("needs").and_then(Value::as_bool) == Some(true) && token.as_ref() != Some(&state.good) {
                    return Err(OpenFailed::from("the token was refused".to_owned()));
                }
                let nonce = ksp_base::paths::random_hex(16).expect("random");
                state.opened.push((name.clone(), nonce.clone()));
                nonce
            };
            let (refuse, warn) = {
                let mut state = control.get();
                (state.faults.remove("refuse"), state.warnings.get(&name).cloned())
            };
            if refuse && let Some(told) = &ctx.on_refused {
                told(REFUSED);
            }
            Ok(Opened {
                target: target.clone(),
                held: Some(Arc::new(Live(nonce))),
                warn,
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
        Box::pin(async move {
            let name = name_of(&opened.target);
            let slow = self.0.get().faults.remove("slowClose");
            if slow {
                wait_in(self.0.close.subscribe(), None).await;
            }
            let mut state = self.0.get();
            state.events.push(format!("close {name}"));
            state.closed.push((name, nonce_of(opened)));
        })
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), "agn".into());
        for key in ["name", "description", "allow"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        record
    }
    fn session_files(&self, opened: &[&Opened], _: &Env) -> Vec<SessionFile> {
        let names: Vec<String> = opened.iter().map(|o| name_of(&o.target)).collect();
        self.0.get().files_seen.push(names.clone());
        if names.is_empty() {
            return Vec::new();
        }
        vec![SessionFile {
            name: "agn-targets.txt".into(),
            text: format!("{}\n", names.join("\n")),
        }]
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        format!("agn target is {state}")
    }
    fn back_message(&self) -> &'static str {
        "the live object is back"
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
            let control = &self.0;
            let name = name_of(target);
            let nonce = nonce_of(ctx.opened);
            let deaf = {
                let mut state = control.get();
                state.calls.push((name.clone(), nonce.clone()));
                state.faults.contains("deafCall")
            };
            if control.hold_calls.load(std::sync::atomic::Ordering::SeqCst) {
                let stop = (!deaf).then(|| ctx.stop.clone());
                if wait_in(control.calls.subscribe(), stop).await {
                    let mut state = control.get();
                    state.cut_calls.push(name.clone());
                    state.events.push(format!("call {name}"));
                    return Ok(Performed {
                        timed_out: true,
                        ..Performed::default()
                    });
                }
            }
            control.get().events.push(format!("call {name}"));
            Ok(Performed {
                exit_code: Some(0),
                stdout: format!("{name} reached {nonce}\n"),
                ..Performed::default()
            })
        })
    }
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async move {
            let control = &self.0;
            let gate = control.probes.subscribe();
            // The answer is that of when the probe began, also when it is held.
            let state = {
                let mut state = control.get();
                state.probes.push((name_of(target), nonce_of(ctx.opened)));
                if state.probe_down { "down" } else { "up" }
            };
            if control.hold_probes.load(std::sync::atomic::Ordering::SeqCst) {
                wait_in(gate, None).await;
            }
            Some(state.to_owned())
        })
    }
    fn agent_section(&self, target: &Object) -> String {
        let name = name_of(target);
        format!("### agn target `{name}`\n- Tool: `agn_call`")
    }
}
