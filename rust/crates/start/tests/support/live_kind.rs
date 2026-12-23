//! test/fixtures/kind-live.js: a test-only brokered kind without a flag. `open` keeps a live object, and `perform` and
//! `probe` reach it through the opened entry.

#![allow(dead_code)]

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::Checked;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Decided, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx, Say, Secrets,
    Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Control {
    /// The description and the live object of each target that opened.
    pub opened: Mutex<Vec<(String, String, usize)>>,
    /// The description and the live object of each probe.
    pub probes: Mutex<Vec<(String, String)>>,
    pub holding: Mutex<Vec<String>>,
    pub aborted: Mutex<Vec<String>>,
    pub gave_up: Mutex<Vec<String>>,
    pub down: Mutex<bool>,
    /// At each close of a target: whether `h1` was stopped while the close waited.
    pub heard: Mutex<Vec<bool>>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Live {
    nonce: String,
    serial: usize,
    say: Say,
}

pub struct LiveKind {
    pub names: &'static Names,
    pub tool: &'static Tool,
    pub control: Arc<Control>,
    /// The open of each target waits for this to be true and then fails.
    pub fails_once: Option<tokio::sync::watch::Receiver<bool>>,
    /// The open of each target waits until a target holds its open.
    pub waits_for_a_hold: bool,
    /// As test/fixtures/kind-brokered.js: a call is answered with the length of the token of the target.
    pub tokens: bool,
}

macro_rules! kind_of {
    ($key:literal, $control:expr) => {
        crate::live_kind::LiveKind {
            names: &ksp_base::traits::Names {
                key: $key,
                flag: None,
                label: $key,
                word: $key,
                noun: concat!($key, " target"),
                count_noun: concat!($key, " target(s)"),
            },
            tool: &ksp_base::traits::Tool {
                name: concat!($key, "_call"),
                name_key: "target",
                detail_key: "command",
                detail: ksp_base::traits::Detail::Text,
            },
            control: $control,
            fails_once: None,
            waits_for_a_hold: false,
            tokens: false,
        }
    };
}
pub(crate) use kind_of;

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

impl Kind for LiveKind {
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
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), self.names.key.into());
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
            if let Some(mut gate) = self.fails_once.clone() {
                let _ = gate.wait_for(|open| *open).await;
                return Err(OpenFailed::from("it went away".to_owned()));
            }
            while self.waits_for_a_hold && lock(&self.control.holding).is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            if let Some(said) = target.get("say") {
                (ctx.say)(&js::to_text(said), false);
            }
            let name = text(target, "name");
            let mut stop = ctx.stop.clone();
            if target.get("hold").and_then(Value::as_bool) == Some(true) {
                lock(&self.control.holding).push(name.clone());
                let _ = stop.wait_for(|stop| *stop).await;
                lock(&self.control.aborted).push(name);
                return Err(OpenFailed::from("stopped".to_owned()));
            }
            if let Some(after) = target.get("after").map(js::to_text) {
                let started = Instant::now();
                while !lock(&self.control.holding).contains(&after) && started.elapsed() < Duration::from_secs(20) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                lock(&self.control.gave_up).push(name);
                return Err(OpenFailed::from("it gave up".to_owned()));
            }
            let serial = lock(&self.control.opened).len() + 1;
            let nonce = ksp_base::paths::random_hex(16).expect("random");
            lock(&self.control.opened).push((text(target, "description"), nonce.clone(), serial));
            let live = Live {
                nonce,
                serial,
                say: ctx.say.clone(),
            };
            Ok(Opened {
                target: target.clone(),
                held: Some(Arc::new(live)),
                ..Opened::default()
            })
        })
    }
    fn close_limit(&self) -> Option<ksp_base::traits::CloseLimit> {
        Some(ksp_base::traits::CloseLimit {
            name: "liveCloseMs",
            limit: Duration::from_secs(5),
        })
    }
    fn close<'a>(&'a self, _: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            // The clean-up waits here: another project hears its stop all the same.
            let started = Instant::now();
            let stopped = || lock(&self.control.aborted).iter().any(|name| name == "h1");
            while !lock(&self.control.holding).is_empty() && !stopped() && started.elapsed() < Duration::from_secs(4) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let heard = stopped();
            lock(&self.control.heard).push(heard);
        })
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), self.names.key.into());
        for key in ["name", "description", "allow"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        record
    }
    fn down_message(&self, _: &Object, state: &str, opened: &Opened) -> String {
        format!("live object {} is {state}", live_of(opened).serial)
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
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        let name = text(target, "name");
        let stdout = if self.tokens {
            let length: usize = ctx.secrets.values().map(|value| value.len()).sum();
            let words = decided.argv.clone().unwrap_or_default().join(" ");
            format!(
                "{} {name}: {words} with a token of {length} characters\n",
                self.names.key
            )
        } else {
            format!("{name} reached {}\n", live_of(ctx.opened).nonce)
        };
        Box::pin(async move {
            Ok(Performed {
                exit_code: Some(0),
                stdout,
                ..Performed::default()
            })
        })
    }
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        let nonce = live_of(ctx.opened).nonce.clone();
        lock(&self.control.probes).push((text(target, "description"), nonce));
        let state = if *lock(&self.control.down) { "down" } else { "up" };
        Box::pin(async move { Some(state.to_owned()) })
    }
    fn agent_section(&self, target: &Object) -> String {
        let name = text(target, "name");
        format!("### {} target `{name}`\n- Tool: `{}`", self.names.key, self.tool.name)
    }
}

fn live_of(opened: &Opened) -> &Live {
    let held = opened.held.as_deref().expect("a live object");
    held.downcast_ref().expect("a live object")
}
