//! A kind that can be tunnelled, in all three ways, for the tests of `open_target`, and the service behind every tunnel
//! (test/fixtures/kind-tunnelled.js). The kind sends one line through the tunnel and reads one back: PING gives PONG.

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::checks::Checked;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::PlaceFile;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CloseLimit, Decided, Duplex, Kind, Names, OpenCtx, OpenFailed, Opened, RecordCtx,
    Secrets, Tool, Tunnel, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// The words of the client of a runs kind, which the fake ssh runs on the last server.
pub const RUN_WORDS: [&str; 4] = ["client", "-init", "/dev/null", "stdin"];

/// The secrets and the missing secrets of one open.
pub type Got = (Env, Vec<(String, String)>);

/// What the tests steer and read back.
pub struct Steer {
    /// One word for each hook, in the order they ran.
    pub said: Mutex<Vec<String>>,
    pub address: Mutex<Result<String, String>>,
    /// The doctor hook waits this long before it asks.
    pub doctor_waits: Mutex<Duration>,
    /// What the doctor hook answers in place of its own check.
    pub doctor_answer: Mutex<Option<(bool, String, Option<String>)>>,
    /// How many connections the doctor hook makes before the one it asks through.
    pub extra_connections: Mutex<usize>,
    /// What `open` fails with, and the secret it gave to the server.
    pub open_fails: Mutex<Option<(String, Option<String>)>>,
    /// The failure of `open` is one of a stop: it says so itself.
    pub open_late: Mutex<bool>,
    /// Said by the doctor hook as it starts, then awaited.
    pub in_doctor: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub warn: Mutex<Option<String>>,
    pub notes: Mutex<Vec<String>>,
    pub secrets: Mutex<Secrets>,
    /// The secrets and missing secrets that `open` got.
    pub got: Mutex<Vec<Got>>,
    pub tunnels: Mutex<Vec<Arc<dyn Tunnel>>>,
    pub closes_after: Mutex<Duration>,
    pub ssh_may_ask: Mutex<bool>,
    /// What the context of `open` had.
    pub context: Mutex<Vec<String>>,
    /// The ports of an entry, for a kind that listens.
    pub ports: Mutex<Option<Vec<i64>>>,
    /// `open` writes the key of this reference into a private file, and names its path in its lines.
    pub places: Mutex<Option<String>>,
    /// `open` waits this long, and says `open began` first.
    pub open_waits: Mutex<Duration>,
    /// The doctor hook makes a connection that stays open after it, and keeps it here.
    pub keeps: Mutex<Option<Vec<Box<dyn Duplex>>>>,
    /// The `open` of a kind that fills its target gives it with this field.
    pub fills: Mutex<Option<String>>,
    /// Run inside `open`, before it answers.
    pub in_open: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Default for Steer {
    fn default() -> Steer {
        Steer {
            said: Mutex::default(),
            address: Mutex::new(Ok("svc.example.com:5432".to_owned())),
            doctor_waits: Mutex::default(),
            doctor_answer: Mutex::default(),
            extra_connections: Mutex::default(),
            open_fails: Mutex::default(),
            open_late: Mutex::default(),
            in_doctor: Mutex::default(),
            warn: Mutex::default(),
            notes: Mutex::default(),
            secrets: Mutex::default(),
            got: Mutex::default(),
            tunnels: Mutex::default(),
            closes_after: Mutex::default(),
            ssh_may_ask: Mutex::default(),
            context: Mutex::default(),
            ports: Mutex::default(),
            places: Mutex::default(),
            open_waits: Mutex::default(),
            in_open: Mutex::default(),
            fills: Mutex::default(),
            keeps: Mutex::default(),
        }
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().expect("a lock")
}

impl Steer {
    pub fn say(&self, what: &str) {
        lock(&self.said).push(what.to_owned());
    }

    pub fn said(&self) -> Vec<String> {
        lock(&self.said).clone()
    }
}

pub struct Tunnelled {
    pub way: TunnelWay,
    pub closes: bool,
    /// Only a brokered kind may take a `tunnel` in an inventory.
    pub brokered: bool,
    pub steer: Arc<Steer>,
}

impl Tunnelled {
    pub fn of(way: TunnelWay) -> (Arc<dyn Kind>, Arc<Steer>) {
        let steer = Arc::new(Steer::default());
        let kind = Tunnelled {
            way,
            closes: true,
            brokered: false,
            steer: steer.clone(),
        };
        (Arc::new(kind), steer)
    }
}

/// One line sent through the tunnel, and the first line that comes back.
pub async fn exchange(tunnel: &Arc<dyn Tunnel>, line: &str) -> Option<String> {
    let mut reply = String::new();
    let send = format!("{line}\n");
    if let Some((host, port, _)) = tunnel.address() {
        let mut socket = tokio::net::TcpStream::connect((host.as_str(), port)).await.ok()?;
        socket.write_all(send.as_bytes()).await.ok()?;
        BufReader::new(&mut socket).read_line(&mut reply).await.ok()?;
    } else {
        let mut stream = tunnel.connect().await.ok()?;
        stream.write_all(send.as_bytes()).await.ok()?;
        BufReader::new(&mut stream).read_line(&mut reply).await.ok()?;
    }
    reply.strip_suffix('\n').map(str::to_owned)
}

impl Kind for Tunnelled {
    fn names(&self) -> &'static Names {
        EchoKind.names()
    }
    fn tool(&self) -> &'static Tool {
        EchoKind.tool()
    }
    fn definition(&self) -> Value {
        EchoKind.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        EchoKind.tool_bullet()
    }
    fn sample(&self) -> Vec<Object> {
        EchoKind.sample()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        EchoKind.validate(entry, place, ctx)
    }
    fn ports(&self, entries: &[Object]) -> Option<Vec<i64>> {
        let ports = lock(&self.steer.ports).clone()?;
        Some(if entries.is_empty() { Vec::new() } else { ports })
    }
    fn prepare(&self, targets: &[Object], _: &Env) -> Result<std::collections::BTreeMap<String, Value>, String> {
        let mut prepared = std::collections::BTreeMap::new();
        for target in targets {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            if name == "bad" {
                return Err("the socket path of bad is too long".to_owned());
            }
            prepared.insert(name.to_owned(), Value::from(format!("prepared {name}")));
        }
        Ok(prepared)
    }
    fn opening_message(&self, _: &Object, extra_ca_bundle: Option<&str>) -> String {
        match extra_ca_bundle {
            Some(file) => format!("echo with {file}"),
            None => "echo".to_owned(),
        }
    }
    fn ssh_may_ask(&self, _: &Object) -> bool {
        *lock(&self.steer.ssh_may_ask)
    }
    fn password_way(&self, target: &Object) -> Option<Object> {
        target.get("passwordEnv").map(|_| target.clone())
    }
    fn secrets(&self, _: &Object) -> Secrets {
        let wanted = lock(&self.steer.secrets);
        Secrets {
            env: wanted.env.clone(),
            files: wanted.files.clone(),
            optional_at_reconnect: wanted.optional_at_reconnect.clone(),
            ..Secrets::default()
        }
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            self.steer.say("open");
            {
                let mut seen = lock(&self.steer.context);
                seen.clear();
                if ctx.login.is_some() {
                    seen.push("login".to_owned());
                }
                if ctx.askpass.is_some() {
                    seen.push("askpass".to_owned());
                }
                if ctx.on_refused.is_some() {
                    seen.push("on_refused".to_owned());
                }
                if ctx.reconnect {
                    seen.push("reconnect".to_owned());
                }
                seen.extend(ctx.prepared.and_then(Value::as_str).map(str::to_owned));
                seen.extend(ctx.secret_files.iter().cloned());
                seen.extend(ctx.secret_files_problem.map(str::to_owned));
                seen.extend(ctx.extra_ca_bundle.map(str::to_owned));
            }
            let mut path = None;
            let places = lock(&self.steer.places).clone();
            if let Some(reference) = places {
                let secrets = Env::from([(reference.clone(), "made-up key".to_owned())]);
                let file = PlaceFile {
                    target: target.get("name").and_then(Value::as_str).unwrap_or_default(),
                    key: "identityFile",
                    value: &reference,
                    secrets: &secrets,
                    stop: None,
                };
                path = ctx.files.place(file).await.ok();
                self.steer.say(&format!("placed {}", path.clone().unwrap_or_default()));
            }
            let waits = *lock(&self.steer.open_waits);
            tokio::time::sleep(waits).await;
            let hook = lock(&self.steer.in_open).clone();
            if let Some(hook) = hook {
                hook();
            }
            let missing = ctx.missing_secrets.into_iter().flatten();
            let missing = missing.map(|(name, why)| (name.clone(), why.clone())).collect();
            lock(&self.steer.got).push((ctx.secrets.clone(), missing));
            if let Some(tunnel) = &ctx.tunnel {
                lock(&self.steer.tunnels).push(tunnel.clone());
                // The listener takes connections while open runs.
                if self.way == TunnelWay::Listener {
                    let reply = exchange(tunnel, "PING").await.unwrap_or_default();
                    self.steer.say(&format!("open got {reply}"));
                }
            }
            if let Some((error, gave_secret)) = lock(&self.steer.open_fails).clone() {
                let error = match &path {
                    Some(path) => format!("{error} {path}"),
                    None => error,
                };
                let late = *lock(&self.steer.open_late);
                return Err(OpenFailed {
                    error,
                    gave_secret,
                    late,
                });
            }
            let named = |text: String| match &path {
                Some(path) => format!("{text} {path}"),
                None => text,
            };
            let mut filled = target.clone();
            match lock(&self.steer.fills).clone() {
                Some(value) => drop(filled.insert("filled".into(), value.into())),
                // A kind that gives no target of its own.
                None => filled.clear(),
            }
            Ok(Opened {
                target: filled,
                warn: lock(&self.steer.warn).clone().map(named),
                notes: lock(&self.steer.notes).clone().into_iter().map(named).collect(),
                ..Opened::default()
            })
        })
    }
    fn close_limit(&self) -> Option<CloseLimit> {
        self.closes.then_some(CloseLimit {
            name: "echoCloseMs",
            limit: Duration::from_secs(5),
        })
    }
    fn close<'a>(&'a self, opened: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            if let Some(value) = opened.target.get("filled").and_then(Value::as_str) {
                self.steer.say(&format!("close got {value}"));
            }
            let wait = *lock(&self.steer.closes_after);
            tokio::time::sleep(wait).await;
            self.steer.say("close");
        })
    }
    fn on_close_timeout(&self, _: &Opened) {
        self.steer.say("close timeout");
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        EchoKind.record(opened, ctx)
    }
    fn down_message(&self, session_target: &Object, state: &str, opened: &Opened) -> String {
        EchoKind.down_message(session_target, state, opened)
    }
    fn back_message(&self) -> &'static str {
        EchoKind.back_message()
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            self.steer.say("doctor");
            let hook = lock(&self.steer.in_doctor).clone();
            if let Some(hook) = hook {
                hook();
            }
            let wait = *lock(&self.steer.doctor_waits);
            tokio::time::sleep(wait).await;
            if lock(&self.steer.keeps).is_some()
                && let Some(tunnel) = ctx.opened.tunnel.clone()
                && let Ok(stream) = tunnel.connect().await
                && let Some(kept) = lock(&self.steer.keeps).as_mut()
            {
                kept.push(stream);
            }
            if let Some((ok, detail, way_out)) = lock(&self.steer.doctor_answer).clone() {
                return Checkup { ok, detail, way_out };
            }
            let Some(tunnel) = ctx.opened.tunnel.clone() else {
                return Checkup {
                    ok: false,
                    detail: "no tunnel".to_owned(),
                    way_out: None,
                };
            };
            let ok = if self.way == TunnelWay::Runs {
                let words = RUN_WORDS.map(str::to_owned);
                let ran = tunnel
                    .run(&words, b"PING", ctx.time_limit, 65536, ctx.stop.clone(), true)
                    .await;
                match ran {
                    Ok(ran) if ran.stdout.contains("\"stdin\":\"PING\"") => true,
                    Ok(ran) => {
                        let detail = match js::trim(&ran.stderr) {
                            "" => format!("exit code {}", ran.exit_code.unwrap_or(-1)),
                            text => text.to_owned(),
                        };
                        return Checkup {
                            ok: false,
                            detail,
                            way_out: None,
                        };
                    }
                    Err(error) => {
                        return Checkup {
                            ok: false,
                            detail: error,
                            way_out: None,
                        };
                    }
                }
            } else {
                let mut held = Vec::new();
                let extra = *lock(&self.steer.extra_connections);
                for _ in 0..extra {
                    held.push(tunnel.connect().await.ok());
                }
                exchange(&tunnel, "PING").await.as_deref() == Some("PONG")
            };
            Checkup {
                ok,
                detail: if ok { "PONG" } else { "no answer to PING" }.to_owned(),
                way_out: None,
            }
        })
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, session_target: &Object) -> String {
        EchoKind.agent_section(session_target)
    }
    fn brokered(&self) -> bool {
        self.brokered
    }
    fn tunnel_way(&self) -> TunnelWay {
        self.way
    }
    fn tunnel_to(&self, _: &Object, _: &Env) -> Result<String, String> {
        self.steer.say("tunnel_to");
        lock(&self.steer.address).clone()
    }
}

/// The service at the end of every tunnel: a loopback server that answers each line. Silent: it ends each connection
/// without an answer.
pub struct Service {
    pub port: u16,
    pub silent: Arc<Mutex<bool>>,
    pub open: Arc<Mutex<BTreeSet<u64>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Service {
    pub async fn start() -> Service {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
        let port = listener.local_addr().expect("a port").port();
        let silent = Arc::new(Mutex::new(false));
        let open: Arc<Mutex<BTreeSet<u64>>> = Arc::default();
        let (quiet, count) = (silent.clone(), open.clone());
        let task = tokio::spawn(async move {
            for id in 0.. {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let (quiet, count) = (quiet.clone(), count.clone());
                lock(&count).insert(id);
                tokio::spawn(async move {
                    let (from, mut to) = socket.split();
                    let mut lines = BufReader::new(from);
                    let mut line = String::new();
                    while !*lock(&quiet) && lines.read_line(&mut line).await.is_ok_and(|n| n > 0) {
                        let answer = match js::trim_end(&line) {
                            "PING" => "PONG".to_owned(),
                            other => format!("VALUE {other}"),
                        };
                        if to.write_all(format!("{answer}\n").as_bytes()).await.is_err() {
                            break;
                        }
                        line.clear();
                    }
                    to.shutdown().await.ok();
                    let mut rest = Vec::new();
                    lines.read_to_end(&mut rest).await.ok();
                    lock(&count).remove(&id);
                });
            }
        });
        Service {
            port,
            silent,
            open,
            task,
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}
