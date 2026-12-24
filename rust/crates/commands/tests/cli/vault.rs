//! test/fixtures/kind-brokered.js with what test/doctor.test.js adds to it: a brokered kind `vault` whose doctor check
//! each target name steers.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ksp_base::allowlist::{Allow, decide};
use ksp_base::checks::{Checked, check_allow, check_keys, check_secret_variable};
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CloseLimit, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, PlaceFile,
    RecordCtx, Secrets, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use serde_json::{Value, json};
use tokio::sync::watch;

/// What a check saw.
#[derive(Clone)]
pub struct Seen {
    pub state: String,
    pub inside: Vec<String>,
    pub root: String,
    pub config: String,
    pub held: bool,
    pub time_limit: Duration,
}

/// What the tests steer and read back. It never holds a secret value.
#[derive(Default)]
pub struct Drill {
    /// The open of a target of this name waits until the value is true.
    pub gate: Mutex<Option<(String, watch::Receiver<bool>)>>,
    pub waiting: Mutex<Vec<String>>,
    pub opened: Mutex<Vec<String>>,
    /// What each open got as `checking`.
    pub checking: Mutex<Vec<bool>>,
    pub closed: Mutex<Vec<String>>,
    pub checked: Mutex<Vec<String>>,
    pub seen: Mutex<Vec<Seen>>,
    pub hanging: Mutex<Vec<String>>,
    /// The checks that were given up while they hung.
    pub aborted: Mutex<Vec<String>>,
    /// The path of the private file of the target `placer`.
    pub placed: Mutex<String>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Vault(pub Arc<Drill>);

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

// Dropped when the future of a check that hangs is given up.
struct Aborted(Arc<Drill>, String);

impl Drop for Aborted {
    fn drop(&mut self) {
        lock(&self.0.aborted).push(self.1.clone());
    }
}

impl Kind for Vault {
    fn names(&self) -> &'static Names {
        &Names {
            key: "vault",
            flag: Some("vault"),
            label: "vlt",
            word: "vault",
            noun: "vault target",
            count_noun: "vault target(s)",
        }
    }

    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "vault_read",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }

    fn definition(&self) -> Value {
        json!({"name": "vault_read", "description": "Read from a test vault.", "inputSchema": {"type": "object"}})
    }

    fn tool_bullet(&self) -> &'static str {
        "- `vault_read { target, command, timeout_seconds? }` - read from a test vault."
    }

    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }

    fn validate(&self, entry: &Object, place: &str, _ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        check_keys(entry, &["name", "tokenEnv", "description", "allow"], place)?;
        let token = entry.get("tokenEnv").cloned().unwrap_or(Value::Null);
        check_secret_variable(&token, &format!("{place}: tokenEnv"), "the token")?;
        check_allow(entry, place, true, false)?;
        let mut target = entry.clone();
        target.insert("kind".into(), "vault".into());
        Ok(target)
    }

    fn brokered(&self) -> bool {
        true
    }

    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: vec![text(target, "tokenEnv")],
            ..Secrets::default()
        }
    }

    fn opening_message(&self, target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        format!("token from {}", text(target, "tokenEnv"))
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let name = text(target, "name");
            lock(&self.0.checking).push(ctx.checking);
            let gate = lock(&self.0.gate).clone();
            if let Some((held, mut open)) = gate
                && held == name
            {
                lock(&self.0.waiting).push(name.clone());
                open.wait_for(|open| *open).await.ok();
            }
            if name == "shut" {
                let token = ctx.secrets.get(&text(target, "tokenEnv")).cloned().unwrap_or_default();
                return Err(format!("denied with {token}").into());
            }
            if name == "chatty" {
                let token = ctx.secrets.get(&text(target, "tokenEnv")).cloned().unwrap_or_default();
                (ctx.say)(&format!("opening with {token}"), false);
            }
            if name == "parrot" {
                (ctx.say)("the value of the command is Qfound-by-a-command", false);
            }
            if name == "placer" {
                let variable = text(target, "tokenEnv");
                let file = PlaceFile {
                    target: &name,
                    key: "identityFile",
                    value: &variable,
                    secrets: ctx.secrets,
                    stop: None,
                };
                let placed = ctx.files.place(file).await?;
                *lock(&self.0.placed) = placed;
            }
            lock(&self.0.opened).push(name.clone());
            let notes = if name == "noted" {
                vec!["a note from open".to_owned()]
            } else {
                Vec::new()
            };
            Ok(Opened {
                target: target.clone(),
                notes,
                ..Opened::default()
            })
        })
    }

    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "vaultCloseMs",
            limit: Duration::from_secs(5),
        })
    }

    fn close<'a>(&'a self, opened: &'a Opened, _env: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            lock(&self.0.closed).push(text(&opened.target, "name"));
        })
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        assert!(text(target, "name") != "odd", "no forms");
        let token = secrets.get(&text(target, "tokenEnv")).cloned().unwrap_or_default();
        vec![format!("b64-{token}")]
    }

    fn record(&self, opened: &Opened, _ctx: &RecordCtx<'_>) -> Object {
        let mut record = opened.target.clone();
        record.insert("state".into(), "up".into());
        record
    }

    fn down_message(&self, _session_target: &Object, _state: &str, _opened: &Opened) -> String {
        "vault is not answering".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "vault is back"
    }

    fn decide(&self, _target: &Object, _input: &Value, _env: &Env) -> Decided {
        decide(&[], &Allow::Rules(Vec::new())).into()
    }

    fn agent_section(&self, session_target: &Object) -> String {
        format!("### vault target `{}`", text(session_target, "name"))
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            let name = text(&ctx.opened.target, "name");
            let variable = text(&ctx.opened.target, "tokenEnv");
            let token = ctx.secrets.get(&variable).cloned().unwrap_or_default();
            lock(&self.0.checked).push(name.clone());
            let state = paths::state_dir(ctx.env).unwrap_or_default();
            let inside = std::fs::read_dir(&state).into_iter().flatten().flatten();
            let mut inside: Vec<String> = inside
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            inside.sort();
            lock(&self.0.seen).push(Seen {
                state,
                inside,
                root: paths::root_state_dir(ctx.env).unwrap_or_default(),
                config: paths::config_dir(ctx.env).unwrap_or_default(),
                held: ctx.env.contains_key(&variable),
                time_limit: ctx.time_limit,
            });
            let answer = |ok, detail: String| Checkup {
                ok,
                detail,
                way_out: None,
            };
            match name.as_str() {
                "leaky" => answer(false, format!("refused {token} as b64-{token}")),
                "boom" => panic!("the check of the test breaks"),
                "placer" => answer(true, format!("the key is at {}", lock(&self.0.placed))),
                "long" => answer(true, "y".repeat(300)),
                "hang" => {
                    lock(&self.0.hanging).push(name.clone());
                    let _aborted = Aborted(self.0.clone(), name.clone());
                    std::future::pending().await
                }
                _ => answer(true, format!("read {} secret", ctx.secrets.len())),
            }
        })
    }
}
