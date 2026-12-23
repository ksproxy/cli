//! test/fixtures/kind-tunnelled.js as far as the tests of a reconnect need it: a brokered kind `tvs` behind an ssh
//! route, whose service answers PING with PONG through the tunnel. Each hook adds a line `tvs|EVENT|NAME|` to the log
//! of the fake ssh, so that one log has the order of both.

#![allow(dead_code)]

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::{Checked, check_allow};
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CloseLimit, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, RecordCtx,
    Secrets, Tool, Tunnel, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// The kind; the log is `KSPROXY_FAKE_LOG` of the environment of the start.
pub struct Tvs {
    pub log: String,
}

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

impl Tvs {
    fn note(&self, event: &str, name: &str) {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&self.log);
        file.and_then(|mut file| file.write_all(format!("tvs|{event}|{name}|\n").as_bytes()))
            .expect("the log");
    }
}

// One line sent through the tunnel, and the first line that comes back.
async fn exchange(tunnel: &Arc<dyn Tunnel>, line: &str) -> Option<String> {
    let mut stream = tunnel.connect().await.ok()?;
    stream.write_all(format!("{line}\n").as_bytes()).await.ok()?;
    let mut reply = String::new();
    let mut lines = BufReader::new(&mut stream);
    let read = lines.read_line(&mut reply);
    tokio::time::timeout(Duration::from_secs(20), read).await.ok()?.ok()?;
    reply.strip_suffix('\n').map(str::to_owned)
}

impl Kind for Tvs {
    fn names(&self) -> &'static Names {
        &Names {
            key: "tvs",
            flag: None,
            label: "tvs",
            word: "tvs",
            noun: "tvs target",
            count_noun: "tvs target(s)",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "tvs_read",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }
    fn definition(&self) -> Value {
        json!({"name": "tvs_read", "description": "Read from a test service.", "inputSchema": {"type": "object"}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- read from a test service."
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), "tvs".into());
        target.entry("description").or_insert_with(|| "".into());
        check_allow(entry, place, true, false)?;
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: vec![text(target, "tokenEnv")],
            ..Secrets::default()
        }
    }
    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        format!("token from {}", text(target, "tokenEnv"))
    }
    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Streams
    }
    fn tunnel_to(&self, target: &Object, _: &Env) -> Result<String, String> {
        self.note("tunnelTo", &text(target, "name"));
        Ok("svc.example.com:5432".to_owned())
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            self.note("doctor", &text(&ctx.opened.target, "name"));
            let reply = match &ctx.opened.tunnel {
                Some(tunnel) => exchange(tunnel, "PING").await,
                None => None,
            };
            let ok = reply.as_deref() == Some("PONG");
            Checkup {
                ok,
                detail: if ok { "PONG" } else { "no answer to PING" }.to_owned(),
                way_out: None,
            }
        })
    }
    fn open<'a>(&'a self, target: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            self.note("open", &text(target, "name"));
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "tvsCloseMs",
            limit: Duration::from_secs(5),
        })
    }
    fn close<'a>(&'a self, opened: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move { self.note("close", &text(&opened.target, "name")) })
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), "tvs".into());
        for key in ["name", "description", "allow", "tokenEnv"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        record
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "tvs is not answering".to_owned()
    }
    fn back_message(&self) -> &'static str {
        "tvs is back"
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
    fn probe<'a>(&'a self, _: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async move {
            let reply = match &ctx.opened.tunnel {
                Some(tunnel) => exchange(tunnel, "PING").await,
                None => None,
            };
            let state = if reply.as_deref() == Some("PONG") { "up" } else { "down" };
            Some(state.to_owned())
        })
    }
    fn agent_section(&self, target: &Object) -> String {
        format!("### tvs target `{}`\n- Tool: `tvs_read`", text(target, "name"))
    }
}
