//! The two test kinds of the comparison with Node, as tests/diff/kinds.mjs.

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::block::block_refusal;
use ksp_base::traits::{
    Boxed, CallCtx, CommandCtx, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Spawn, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, checks, js};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Fake {
    pub brokered: bool,
    /// The kind stands in for mcp: the tool mcp_call, whose call is an object.
    pub routed: bool,
    /// The tool has a name that a tool of a session could have.
    pub named: bool,
}

fn list(value: Option<&Value>) -> Vec<String> {
    let items = value.and_then(Value::as_array).into_iter().flatten();
    items.filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

impl Kind for Fake {
    fn listed(&self) -> bool {
        boom("listed");
        true
    }
    fn scrub_text(&self, text: String, _targets: &[Object]) -> String {
        boom("scrub_text");
        text
    }
    fn names(&self) -> &'static Names {
        const fn names(key: &'static str, label: &'static str, noun: &'static str) -> Names {
            Names {
                key,
                flag: None,
                label,
                word: key,
                noun,
                count_noun: "",
            }
        }
        const RUN: Names = names("fake", "fake", "fake target");
        const SENT: Names = names("fakeb", "fkb", "brokered target");
        const ROUTED: Names = names("mcp", "mcp", "MCP server");
        if self.routed {
            return &ROUTED;
        }
        if self.brokered { &SENT } else { &RUN }
    }
    fn tool(&self) -> &'static Tool {
        const fn tool(name: &'static str) -> Tool {
            Tool {
                name,
                name_key: "target",
                detail_key: "command",
                detail: Detail::Text,
            }
        }
        const RUN: Tool = tool("fake_exec");
        const SENT: Tool = tool("fakeb_exec");
        const NAMED: Tool = tool("jira__fixed");
        if self.named {
            return &NAMED;
        }
        const ROUTED: Tool = Tool {
            name: "mcp_call",
            name_key: "target",
            detail_key: "request",
            detail: Detail::Object,
        };
        if self.routed {
            return &ROUTED;
        }
        if self.brokered { &SENT } else { &RUN }
    }
    fn audited_detail(&self, call: &Value) -> Option<Value> {
        boom("audited_detail");
        self.routed.then(|| call.clone())
    }
    fn brokered(&self) -> bool {
        self.brokered
    }
    fn cut_hint(&self) -> Option<&'static str> {
        boom("cut_hint");
        (!self.brokered).then_some("read less")
    }
    fn words_not_for_review(&self, argv: &[String]) -> Option<String> {
        boom("words_not_for_review");
        (argv.first().is_some_and(|w| w == "private" || w == "both")).then(|| "the fake words".to_owned())
    }
    fn not_for_review(&self, argv: &[String]) -> Option<String> {
        boom("not_for_review");
        (argv.first().is_some_and(|w| w == "hidden" || w == "both")).then(|| "the fake kind".to_owned())
    }
    fn scrub_dirs(&self, targets: &[Object]) -> Vec<(String, String)> {
        boom("scrub_dirs");
        let dirs = targets.iter().flat_map(|t| list(t.get("dirs")));
        assert!(
            !targets.iter().any(|t| t.contains_key("panics_scrub")),
            "panic-with-S3cr3t in the scrub"
        );
        dirs.map(|dir| (dir, "<d>".to_owned())).collect()
    }
    fn list_fields(&self, target: &Object) -> Object {
        boom("list_fields");
        let extra = self.brokered.then(|| target.get("extra")).flatten();
        // As mcp: the tools of the record under `tools`.
        let tools = self.routed.then(|| target.get("tools")).flatten();
        let extra = extra.map(|v| ("extra".to_owned(), v.clone()));
        extra
            .into_iter()
            .chain(tools.map(|v| ("tools".to_owned(), v.clone())))
            .collect()
    }
    fn hidden_forms(&self, target: &Object, _secrets: &Env) -> Vec<String> {
        boom("hidden_forms");
        list(target.get("forms"))
    }
    fn hidden_now(&self, opened: &Opened) -> Vec<String> {
        boom("hidden_now");
        if let Some(counted) = opened.held.as_ref().and_then(|h| h.downcast_ref::<Counted>()) {
            counted.1.lock().expect("the lock").push(counted.0.count());
        }
        if opened.extras.get("panics").is_some_and(|p| p == "hidden") {
            panic!("panic-with-S3cr3t in the hidden texts");
        }
        let mut now = list(opened.extras.get("now"));
        // What `perform` learned during a call.
        if let Some(learned) = opened.held.as_ref().and_then(|h| h.downcast_ref::<Learned>()) {
            let learned = learned.0.lock().expect("the lock").clone();
            assert!(
                learned.is_empty() || opened.extras.get("panics").is_none_or(|p| p != "later"),
                "panic-with-S3cr3t in the hidden texts after the call"
            );
            now.extend(learned);
        }
        now
    }
    fn shown_secrets(&self, target: &Object) -> Vec<String> {
        boom("shown_secrets");
        list(target.get("shown"))
    }
    fn refused_reason(&self, opened: &Opened) -> Option<&'static str> {
        boom("refused_reason");
        opened.extras.get("refused").map(|_| "the server refused the token")
    }
    fn decide(&self, target: &Object, input: &Value, _env: &Env) -> Decided {
        boom("decide");
        assert!(!target.contains_key("panics_decide"), "panic-with-S3cr3t in decide");
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let allow = match target.get("allow") {
            Some(Value::String(any)) if any == "any" => Allow::Any,
            other => Allow::Rules(list(other)),
        };
        // As a kind with files of this machine: a command that names a protected file is refused.
        let kept = list(target.get("protected"));
        let allow = if target.contains_key("shows_protected") && words.iter().any(|w| kept.contains(w)) {
            Allow::Rules(Vec::new())
        } else {
            allow
        };
        let ruled = block_refusal(&words, &list(target.get("block"))).unwrap_or_else(|| decide(&words, &allow));
        let not_reviewed =
            (!ruled.is_allowed() && words.iter().any(|w| w == "nr")).then(|| "the fake kind says no".to_owned());
        Decided {
            argv: Some(words),
            not_reviewed,
            ..ruled.into()
        }
    }
    fn command(&self, target: &Object, _decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> {
        boom("command");
        if target.contains_key("nocommand") {
            return Err("no command for this target".to_owned());
        }
        let program = if target.get("missing") == Some(&Value::Bool(true)) {
            "/var/tmp/ksdiff/no-such-program"
        } else {
            "/bin/sh"
        };
        let code = target.get("code").and_then(Value::as_u64).unwrap_or(0);
        // A program that leaves one behind, which holds its streams open.
        let script = if target.contains_key("shows_protected") {
            "printf %s \"$4\""
        } else if target.contains_key("leaves") {
            "cat \"$1\"; cat \"$2\" >&2; sleep 3 & exit \"$3\""
        } else {
            "cat \"$1\"; cat \"$2\" >&2; exit \"$3\""
        };
        let args = [
            "-c",
            script,
            "sh",
            &format!("{}/out", ctx.dir),
            &format!("{}/err", ctx.dir),
            &code.to_string(),
            &list(target.get("protected")).join(","),
        ];
        let env = ctx.env.get("PATH").map(|p| ("PATH".to_owned(), p.clone()));
        Ok(Spawn {
            program: program.to_owned(),
            args: args.map(str::to_owned).into(),
            env: env.into_iter().collect(),
            ..Spawn::default()
        })
    }
    fn state<'a>(&'a self, target: &'a Object, _env: &'a Env) -> Boxed<'a, String> {
        boom("state");
        let state = if target.get("gone") == Some(&Value::Bool(true)) {
            "down"
        } else {
            "up"
        };
        let slow = target.contains_key("slow");
        Box::pin(async move {
            if slow {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            state.to_owned()
        })
    }
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        _decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        boom("perform");
        let extras = &ctx.opened.extras;
        let wait = extras.get("wait").and_then(Value::as_u64);
        let stubborn = extras.contains_key("stubborn");
        let fails = extras.get("fails").and_then(Value::as_str).map(str::to_owned);
        if let (Some(learned), Some(token)) = (
            ctx.opened.held.as_ref().and_then(|h| h.downcast_ref::<Learned>()),
            extras.get("learns").and_then(Value::as_str),
        ) {
            learned.0.lock().expect("the lock").push(token.to_owned());
        }
        let mut stop = ctx.stop.clone();
        // How long `perform` still works once it heard the stop.
        let lingers = extras.get("lingers").and_then(Value::as_u64).unwrap_or(0);
        let mut result = extras.get("result").cloned().unwrap_or_default();
        if extras.contains_key("limits") {
            result = serde_json::json!({"exitCode": 0, "stdout": format!("{} {}", ctx.max_bytes, ctx.time_limit.as_secs()), "stderr": ""});
        }
        // What the object that `perform` got says, so that a test sees which one it was.
        if let Some(mark) = target.get("mark").and_then(Value::as_str) {
            let stdout = format!("{}{mark}", result["stdout"].as_str().unwrap_or_default());
            result["stdout"] = stdout.into();
        }
        if target.contains_key("shows_protected") {
            result = serde_json::json!({"stdout": list(target.get("protected")).join(",")});
        }
        let text = |key: &str| result[key].as_str().unwrap_or_default().to_owned();
        let flag = |key: &str| result[key] == true;
        let performed = Performed {
            exit_code: result["exitCode"].as_i64().and_then(|c| i32::try_from(c).ok()),
            stdout: text("stdout"),
            stderr: text("stderr"),
            http_status: result["httpStatus"].as_u64().and_then(|c| u16::try_from(c).ok()),
            timed_out: flag("timedOut"),
            truncated: flag("truncated"),
            cut_off: flag("cutOff"),
            own_stderr: flag("ownStderr"),
        };
        Box::pin(async move {
            if let Some(seconds) = wait {
                let sleep = tokio::time::sleep(Duration::from_secs(seconds));
                if stubborn {
                    sleep.await;
                } else {
                    tokio::select! {
                        () = sleep => {}
                        () = async { stop.wait_for(|on| *on).await.ok(); } => tokio::time::sleep(Duration::from_millis(lingers)).await,
                    }
                }
            }
            match fails.as_deref() {
                Some("panic") => panic!("the fake kind fails"),
                Some("panic later") => panic!("panic-with-S3cr3t after a wait"),
                Some(text) => Err(text.to_owned()),
                None => Ok(performed),
            }
        })
    }
    fn definition(&self) -> Value {
        boom("definition");
        serde_json::json!({"name": self.tool().name,
            "inputSchema": {"type": "object", "properties": {"target": {"type": "string"}}}})
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn agent_section(&self, _target: &Object) -> String {
        String::new()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _place: &str, _ctx: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
        Ok(entry.clone())
    }
    fn opening_message(&self, _target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, target: &'a Object, _ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn record(&self, opened: &Opened, _ctx: &RecordCtx<'_>) -> Object {
        opened.target.clone()
    }
    fn down_message(&self, _target: &Object, state: &str, _opened: &Opened) -> String {
        state.to_owned()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
}

/// The method that panics, for tests/panics.rs; no other test binary sets it.
pub static BOOM: Mutex<&str> = Mutex::new("");

fn boom(method: &str) {
    let hit = *BOOM.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == method;
    assert!(!hit, "panic-with-S3cr3t in {method}");
}

/// What `perform` of the brokered kind learned during a call (`Opened::held`).
#[derive(Default)]
pub struct Learned(pub Mutex<Vec<String>>);

/// How many calls were counted as running each time the kind was asked for its hidden texts.
pub struct Counted(pub ksp_agent::tools::Running, pub Mutex<Vec<usize>>);

/// The stand-ins and a kind whose tool has the name `jira__fixed`.
pub fn named_kinds() -> Kinds {
    let mut kinds = ksp_base::stand_ins::kinds();
    kinds.0.push(Arc::new(Fake {
        brokered: false,
        routed: false,
        named: true,
    }));
    kinds
}

/// The stand-ins with `mcp` replaced by a brokered test kind.
pub fn routed_kinds() -> Kinds {
    let mut kinds = ksp_base::stand_ins::kinds();
    kinds.0.retain(|kind| kind.names().key != "mcp");
    kinds.0.push(Arc::new(Fake {
        brokered: true,
        routed: true,
        named: false,
    }));
    kinds
}

/// The stand-ins with the two test kinds after them.
pub fn diff_kinds() -> Kinds {
    let mut kinds = ksp_base::stand_ins::kinds();
    kinds.0.push(Arc::new(Fake {
        brokered: false,
        routed: false,
        named: false,
    }));
    kinds.0.push(Arc::new(Fake {
        brokered: true,
        routed: false,
        named: false,
    }));
    kinds
}
