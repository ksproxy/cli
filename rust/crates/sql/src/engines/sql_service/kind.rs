//! The kind that postgres and mysql are (`sqlServiceKind`, wrapped by `withConnection`): what differs per server is a
//! `SqlKind`.

use super::client::{Failure, ServerAsked, tls_failure};
use super::decide::{
    block_rule_warnings, blocked_line, blocked_statement, check_read_only, check_sql_allow, check_sql_block,
    decide_statement, first_writing, statement_field_warnings, thrown,
};
use super::{check_db_host, check_db_name};
use crate::engines::sql::{Dialect, Finding, read_statement, sql_rule_warnings, statement_not_text, word_starts};
use crate::engines::sql_connection as connection;
use ksp_base::allowlist::{self, Allow, Decision};
use ksp_base::checks::{
    Checked, InventoryError, absolute_path, check_integer, check_keys, check_review, check_secret_variable,
};
use ksp_base::command::{Client, Output, resolve_program, run_client};
use ksp_base::doctor::{self, DOCTOR_MAX_BYTES, client_verdict};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, shared, spans};
use serde_json::{Value, json};
use std::ffi::CString;
use std::time::Duration;
use tokio::sync::watch;

const BASE_KEYS: [&str; 13] = [
    "name",
    "host",
    "port",
    "database",
    "user",
    "passwordEnv",
    "readOnly",
    "tls",
    "caFile",
    "description",
    "allow",
    "block",
    "review",
];
const TLS_MODES: [&str; 3] = ["verify", "require", "prefer"];
/// The time limit of the question at open; one that ends at it opens the target.
const TLS_CHECK: Duration = Duration::from_secs(5);
/// The question at open: every server here answers it, with its name in the text.
const VERSION_QUERY: &str = "select version()";
/// The warning for a read-only target on a server that takes the read-only setting and writes all the same.
pub const NOT_HELD: &str = "this server does not hold read-only: use an account that may only read";
const CUT_HINT: &str = "fewer columns, a WHERE and a LIMIT, or count(*) first";

/// What one run of the client needs beside the target and the statement. It holds the password.
pub struct Run<'a> {
    pub password: Option<&'a str>,
    pub timeout_ms: Option<u64>,
    /// The loopback address and port of the tunnel.
    pub tunnel: Option<(&'a str, u16)>,
    /// The bundle of the extra CAs, for a target that uses it.
    pub ca_bundle: Option<&'a str>,
    /// What the decision of the call said the run needs.
    pub decided: &'a Object,
    /// The question at open.
    pub probe: bool,
    pub startup_options: bool,
}

/// How the client is called for one statement.
pub struct Invocation {
    pub fixed_args: Vec<String>,
    pub words: Vec<String>,
    pub child_env: Env,
    pub folder_paths: &'static [(&'static str, &'static str)],
}

/// What a server says about the client program, at open and for the doctor check.
pub struct ClientCheck<'a> {
    pub target: &'a Object,
    pub program: &'a str,
    pub env: &'a Env,
    pub stop: watch::Receiver<bool>,
    pub tunnelled: bool,
}

/// What differs between postgres and mysql.
pub trait SqlKind: Send + Sync + 'static {
    fn names(&self) -> &'static Names;
    fn tool(&self) -> &'static Tool;
    fn title(&self) -> &'static str;
    fn tool_bullet(&self) -> &'static str;
    fn dialect(&self) -> Dialect;
    fn default_port(&self) -> u16;
    fn sample(&self) -> Vec<Object>;
    fn extra_keys(&self) -> &'static [&'static str] {
        &[]
    }
    fn extra(&self, _entry: &Object, _place: &str) -> Checked<Object> {
        Ok(Object::new())
    }
    /// The findings of the fixed lists of the kind.
    fn findings(&self, words: &[String]) -> Vec<Finding>;
    fn program(&self, target: &Object, env: &Env) -> String;
    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation;
    /// The server that the answer to `select version()` names.
    fn server_of(&self, value: &str) -> Option<&'static str>;
    /// What a call that passed these findings needs at its run.
    fn run_of(&self, _passed: &[Finding]) -> Object {
        Object::new()
    }
    /// The text of a failed run says that a connection pooler refused the startup options.
    fn startup_refused(&self, _stderr: &str) -> bool {
        false
    }
    /// The servers that take the read-only setting and write all the same.
    fn not_holding(&self) -> &'static [&'static str];
    /// The family of the client program, learned before the TLS check.
    fn client_family<'a>(&'a self, _check: ClientCheck<'a>) -> Boxed<'a, Result<Option<String>, Failure>> {
        Box::pin(async { Ok(None) })
    }
    /// A fixed text that the doctor check adds for the owner.
    fn doctor_advice<'a>(&'a self, _check: ClientCheck<'a>, _result: &'a Output) -> Boxed<'a, Option<&'static str>> {
        Box::pin(async { None })
    }
    /// The password as a reply of this client can show it, where that is not the password as it is.
    fn printed_forms(&self, password: &str) -> Vec<String>;
    fn notes(&self) -> Vec<String>;
    fn tunnel_problem(&self, _target: &Object) -> Option<String> {
        None
    }
    /// The client checks the certificate against the real host name even through a tunnel.
    fn checks_certificate(&self) -> bool {
        false
    }
}

pub struct SqlService<K>(pub K);

/// The places of the words of a statement in the statement as the log keeps it, whole.
pub(crate) fn places(input: &Value, dialect: Dialect) -> Option<spans::Places> {
    let statement = input.as_str()?;
    let words = read_statement(statement, dialect).unwrap_or_default();
    let starts = if words.is_empty() {
        Vec::new()
    } else {
        word_starts(statement, dialect).unwrap_or_default()
    };
    let places: Vec<(usize, usize)> = starts.into_iter().zip(words.iter().map(|w| js::len(w))).collect();
    spans::statement_places(statement, &places).ok()
}

/// The text of a field as a template of JavaScript writes it.
pub(crate) fn shown(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

/// The text of a field, when it is one.
pub(crate) fn text<'a>(target: &'a Object, key: &str) -> Option<&'a str> {
    target.get(key).and_then(Value::as_str)
}

/// readOnly is on unless it is `false` itself.
pub(crate) fn read_only(target: &Object) -> bool {
    target.get("readOnly") != Some(&Value::Bool(false))
}

fn refuse<T>(message: String) -> Checked<T> {
    Err(InventoryError(message))
}

/// TLS is the owner's choice, never required: left out, it is prefer, and verify when the entry names a caFile.
fn check_tls(entry: &Object, place: &str) -> Checked<String> {
    let Some(tls) = entry.get("tls") else {
        let tls = if entry.contains_key("caFile") {
            "verify"
        } else {
            "prefer"
        };
        return Ok(tls.to_owned());
    };
    match tls.as_str().filter(|tls| TLS_MODES.contains(tls)) {
        Some(tls) => Ok(tls.to_owned()),
        None => refuse(format!("{place}: tls: must be \"verify\", \"require\" or \"prefer\"")),
    }
}

/// The CA file a verify target trusts: absolute or after ~/, expanded and normalised; null when left out.
fn check_ca_file(entry: &Object, tls: &str, place: &str) -> Checked<Value> {
    let Some(value) = entry.get("caFile") else {
        return Ok(Value::Null);
    };
    let file = absolute_path(value, &format!("{place}: caFile"))?;
    let file = js::path::resolve_in("/", &[&file]);
    if tls != "verify" {
        return refuse(format!(
            "{place}: caFile: is used only with \"tls\": \"verify\"; this target has \"tls\": \"{tls}\""
        ));
    }
    Ok(file.into())
}

fn ca_file_error(file: &str) -> String {
    format!("caFile {file} is not a file that can be read")
}

fn is_readable_file(file: &str) -> bool {
    let Ok(name) = CString::new(file) else {
        return false;
    };
    // `name` is a text that ends with its one NUL.
    let readable = unsafe { libc::access(name.as_ptr(), libc::R_OK) } == 0;
    readable && std::fs::metadata(file).is_ok_and(|found| found.is_file())
}

/// The caFile of a target that names one and cannot be read.
fn unreadable_ca_file(target: &Object) -> Option<String> {
    let file = target.get("caFile").filter(|file| !file.is_null())?;
    let file = js::to_text(file);
    (!is_readable_file(&file)).then(|| ca_file_error(&file))
}

/// The bundle of the extra CAs that a target uses: a verify target without a caFile of its own.
fn bundle_of<'a>(target: &Object, bundle: Option<&'a str>) -> Option<&'a str> {
    let uses = text(target, "tls") == Some("verify") && target.get("caFile") == Some(&Value::Null);
    bundle.filter(|_| uses)
}

fn tls_text(target: &Object, ca_bundle: Option<&str>) -> String {
    let tls = shown(target, "tls");
    if target.get("caFile") != Some(&Value::Null) {
        return format!("TLS {tls} with caFile");
    }
    match ca_bundle {
        None => format!("TLS {tls}"),
        Some(_) => format!("TLS {tls} with the extra CAs"),
    }
}

fn address(target: &Object) -> String {
    connection::named_address(target).unwrap_or_else(|| {
        format!(
            "{}@{}:{}/{}",
            shown(target, "user"),
            shown(target, "host"),
            shown(target, "port"),
            shown(target, "database")
        )
    })
}

fn password_of<'a>(target: &Object, secrets: &'a Env) -> Option<&'a str> {
    secrets.get(&shown(target, "passwordEnv")).map(String::as_str)
}

/// Where the client of a run connects through a tunnel, and the name of the port forward that carries it.
struct Through {
    host: String,
    port: u16,
    forward: Option<String>,
}

fn through(tunnel: Option<&std::sync::Arc<dyn ksp_base::traits::Tunnel>>) -> Option<Through> {
    let (host, port, forward) = tunnel?.address()?;
    Some(Through { host, port, forward })
}

/// One run of the client for a statement, with the limits of a question of ksproxy itself or of a call.
struct Ask<'a> {
    program: &'a str,
    env: &'a Env,
    invocation: Invocation,
    timeout: Duration,
    max_bytes: usize,
    stop: watch::Receiver<bool>,
}

async fn ask(ask: Ask<'_>) -> std::io::Result<Output> {
    run_client(Client {
        program: ask.program,
        fixed_args: &ask.invocation.fixed_args,
        words: &ask.invocation.words,
        env: ask.env,
        child_env: &ask.invocation.child_env,
        folder_paths: ask.invocation.folder_paths,
        home_in_work_folder: false,
        timeout: ask.timeout,
        max_bytes: ask.max_bytes,
        stop: Some(ask.stop),
        input: None,
    })
    .await
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// What the question at open is asked with.
struct AskServer<'a> {
    target: &'a Object,
    program: &'a str,
    env: &'a Env,
    secrets: &'a Env,
    stop: watch::Receiver<bool>,
    tunnel: Option<Through>,
    ca_bundle: Option<&'a str>,
}

impl<K: SqlKind> SqlService<K> {
    fn startup_refused(&self, result: &Output) -> bool {
        result.exit_code != Some(0) && !result.timed_out && self.0.startup_refused(&result.stderr)
    }

    /// One run with the fixed settings of a question of ksproxy itself.
    async fn question(
        &self,
        asked: &AskServer<'_>,
        statement: &str,
        startup_options: bool,
        probe: bool,
        time: Duration,
    ) -> std::io::Result<Output> {
        let empty = Object::new();
        let run = Run {
            password: password_of(asked.target, asked.secrets),
            timeout_ms: Some(millis(time)),
            tunnel: asked.tunnel.as_ref().map(|t| (t.host.as_str(), t.port)),
            ca_bundle: asked.ca_bundle,
            decided: &empty,
            probe,
            startup_options,
        };
        ask(Ask {
            program: asked.program,
            env: asked.env,
            invocation: self.0.invocation(asked.target, statement, &run),
            timeout: time,
            max_bytes: DOCTOR_MAX_BYTES,
            stop: asked.stop.clone(),
        })
        .await
    }

    /// The question at open, asked once for every tls mode; once more without the startup options when a pooler refuses
    /// them. A failure that is not about TLS, a client that could not run, the time limit and a stop give neither failure
    /// nor server, so the target opens as before.
    async fn ask_server(&self, asked: AskServer<'_>) -> ServerAsked {
        let mut out = ServerAsked::default();
        let mut result = self.question(&asked, VERSION_QUERY, true, true, TLS_CHECK).await;
        if result.as_ref().is_ok_and(|result| self.startup_refused(result)) {
            out.no_startup_options = true;
            result = self.question(&asked, VERSION_QUERY, false, true, TLS_CHECK).await;
        }
        let Ok(result) = result else { return out };
        if result.timed_out {
        } else if result.exit_code == Some(0) {
            out.server = self
                .0
                .server_of(js::trim(result.stdout.split('\n').nth(1).unwrap_or_default()));
        } else if text(asked.target, "tls") != Some("prefer") {
            let forward = asked.tunnel.as_ref().and_then(|t| t.forward.as_deref());
            out.failure = tls_failure(&result.stderr, asked.target, asked.ca_bundle, forward);
        }
        out
    }

    async fn open_target(
        &self,
        target: &Object,
        inventory: Object,
        secrets: &Env,
        ctx: &OpenCtx<'_>,
    ) -> Result<Opened, OpenFailed> {
        let program = resolve_program(&self.0.program(target, ctx.env), ctx.env)?;
        if let Some(error) = unreadable_ca_file(target) {
            return Err(error.into());
        }
        let ca_bundle = bundle_of(target, ctx.extra_ca_bundle);
        let family = self
            .0
            .client_family(ClientCheck {
                target,
                program: &program,
                env: ctx.env,
                stop: ctx.stop.clone(),
                tunnelled: ctx.tunnel.is_some(),
            })
            .await;
        let mut filled = target.clone();
        let asked = match &family {
            Ok(family) => {
                if let Some(family) = family {
                    filled.insert("family".to_owned(), family.clone().into());
                }
                self.ask_server(AskServer {
                    target: &filled,
                    program: &program,
                    env: ctx.env,
                    secrets,
                    stop: ctx.stop.clone(),
                    tunnel: through(ctx.tunnel.as_ref()),
                    ca_bundle,
                })
                .await
            }
            Err(failure) => ServerAsked {
                failure: Some(failure.clone()),
                ..ServerAsked::default()
            },
        };
        if let Some(failure) = asked.failure {
            (ctx.say)(&failure.way_out, false);
            return Err(failure.error.into());
        }
        let mut extras = Object::new();
        extras.insert("program".to_owned(), program.into());
        if let Some(bundle) = ca_bundle {
            extras.insert("caBundle".to_owned(), bundle.into());
        }
        if let Ok(Some(family)) = family {
            extras.insert("family".to_owned(), family.into());
        }
        if let Some(server) = asked.server {
            extras.insert("server".to_owned(), server.into());
        }
        if asked.no_startup_options {
            extras.insert("startupOptions".to_owned(), false.into());
        }
        let warned = read_only(target)
            && asked
                .server
                .is_some_and(|server| self.0.not_holding().contains(&server));
        Ok(Opened {
            target: inventory,
            extras,
            notes: if warned { vec![NOT_HELD.to_owned()] } else { Vec::new() },
            ..Opened::default()
        })
    }

    async fn checkup(&self, ctx: CheckCtx<'_>) -> Checkup {
        let not_ok = |detail: String, way_out: Option<String>| Checkup {
            ok: false,
            detail,
            way_out,
        };
        let inner = match connection::inner_of(
            &ctx.opened.target,
            ctx.secrets,
            |password| self.0.printed_forms(password),
            ctx.opened.tunnel.is_some(),
        ) {
            Ok(inner) => inner,
            Err(error) => return not_ok(error, None),
        };
        let opened = &ctx.opened.extras;
        let program = match text(opened, "program") {
            Some(program) => program.to_owned(),
            None => {
                let program = self.0.program(&inner.target, ctx.env);
                match resolve_program(&program, ctx.env) {
                    Err(error) => return not_ok(error, None),
                    Ok(program) => match unreadable_ca_file(&inner.target) {
                        Some(error) => return not_ok(error, None),
                        None => program,
                    },
                }
            }
        };
        // What open learned, or for the entry of the trial, which open has not seen, the family now.
        let mut target = inner.target.clone().into_owned();
        if let Some(server) = opened.get("server") {
            target.insert("server".to_owned(), server.clone());
        }
        let family = match opened.get("family") {
            Some(family) => Some(family.clone()),
            None => {
                let check = ClientCheck {
                    target: &inner.target,
                    program: &program,
                    env: ctx.env,
                    stop: ctx.stop.clone(),
                    tunnelled: ctx.opened.tunnel.is_some(),
                };
                match self.0.client_family(check).await {
                    Ok(family) => family.map(Value::from),
                    Err(failure) => return not_ok(failure.error, Some(failure.way_out)),
                }
            }
        };
        if let Some(family) = family {
            target.insert("family".to_owned(), family);
        }
        let ca_bundle = text(opened, "caBundle").or_else(|| bundle_of(&target, ctx.extra_ca_bundle));
        let asked = AskServer {
            target: &target,
            program: &program,
            env: ctx.env,
            secrets: &inner.secrets,
            stop: ctx.stop.clone(),
            tunnel: through(ctx.opened.tunnel.as_ref()),
            ca_bundle,
        };
        let startup_options = opened.get("startupOptions") != Some(&Value::Bool(false));
        let mut result = self
            .question(&asked, "select 1", startup_options, false, ctx.time_limit)
            .await;
        if startup_options && result.as_ref().is_ok_and(|result| self.startup_refused(result)) {
            result = self.question(&asked, "select 1", false, false, ctx.time_limit).await;
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => return not_ok(js::system_error(&error, "spawn", &[&program]), None),
        };
        let failed = result.exit_code != Some(0) && !result.timed_out && text(&target, "tls") != Some("prefer");
        let forward = asked.tunnel.as_ref().and_then(|t| t.forward.as_deref());
        if let Some(failure) = failed
            .then(|| tls_failure(&result.stderr, &target, ca_bundle, forward))
            .flatten()
        {
            return not_ok(failure.error, Some(failure.way_out));
        }
        // Without the password the JavaScript throws here, which ksproxy doctor reports with this text.
        let Some(password) = password_of(&target, &inner.secrets) else {
            return not_ok("the check failed".to_owned(), None);
        };
        let hidden = doctor::hidden_of(
            inner.secrets.values().map(String::as_str),
            &self.0.printed_forms(password),
        );
        let stopped = *ctx.stop.borrow();
        let checked = doctor::Checked {
            exit_code: result.exit_code,
            stdout: &result.stdout,
            stderr: &result.stderr,
            timed_out: result.timed_out,
            reason: None,
        };
        let verdict = client_verdict(
            &checked,
            self.0.names().word,
            &|_| Some("select 1 answered".to_owned()),
            &hidden,
            stopped,
        );
        let advice = if result.timed_out || stopped {
            None
        } else {
            let check = ClientCheck {
                target: &target,
                program: &program,
                env: ctx.env,
                stop: ctx.stop.clone(),
                tunnelled: ctx.opened.tunnel.is_some(),
            };
            self.0.doctor_advice(check, &result).await
        };
        Checkup {
            ok: verdict.ok,
            detail: match advice {
                None => verdict.detail,
                Some(advice) => format!("{}; {advice}", verdict.detail),
            },
            way_out: None,
        }
    }

    fn check_entry(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let keys: Vec<&str> = BASE_KEYS.iter().chain(self.0.extra_keys()).copied().collect();
        check_keys(entry, &keys, place)?;
        let host = check_db_host(entry.get("host"), place)?;
        let port = check_integer(
            entry.get("port"),
            self.0.default_port().into(),
            1,
            65535,
            &format!("{place}: port"),
        )?;
        let database = check_db_name(entry.get("database"), &format!("{place}: database"))?;
        let user = check_db_name(entry.get("user"), &format!("{place}: user"))?;
        let password_env = check_secret_variable(
            entry.get("passwordEnv").unwrap_or(&Value::Null),
            &format!("{place}: passwordEnv"),
            "the password",
        )?;
        let read_only = check_read_only(entry.get("readOnly"), place)?;
        let tls = check_tls(entry, place)?;
        let ca_file = check_ca_file(entry, &tls, place)?;
        let allow = check_sql_allow(entry, place, self.0.names().noun, self.0.dialect())?;
        let block = check_sql_block(entry, place, self.0.dialect())?;
        let mut target = Object::new();
        let mut put = |key: &str, value: Value| {
            target.insert(key.to_owned(), value);
        };
        put("kind", self.0.names().key.into());
        // The checks that all entries pass come first, so there is a name.
        if let Some(name) = entry.get("name") {
            put("name", name.clone());
        }
        put("host", host.into());
        put("port", port);
        put("database", database.into());
        put("user", user.into());
        put("passwordEnv", password_env.into());
        put("readOnly", read_only.into());
        put("tls", tls.into());
        put("caFile", ca_file);
        for (key, value) in self.0.extra(entry, place)? {
            put(&key, value);
        }
        let description = entry.get("description").filter(|d| !d.is_null());
        put("description", description.cloned().unwrap_or_else(|| "".into()));
        put("allow", json!(allow));
        put("block", json!(block));
        let review = check_review(entry, place, ctx.reviewers, &Allow::Rules(allow), false)?;
        target.extend(review);
        Ok(target)
    }

    fn decide_call(&self, target: &Object, input: &Value) -> Decided {
        let dialect = self.0.dialect();
        let read = match input.as_str() {
            Some(statement) => read_statement(statement, dialect),
            None => Err(statement_not_text()),
        };
        let words = match read {
            Ok(words) => words,
            Err(error) => {
                let mut decision = thrown(error.message.clone(), error.short.clone());
                if let Decision::Refused(refused) = &mut decision {
                    refused.trace = allowlist::trace_when_marking(|| allowlist::reader_trace(&error));
                }
                return Decided::from(decision);
            }
        };
        if let Some(blocked) = blocked_statement(&words, target, dialect) {
            return Decided::from(blocked);
        }
        let writing = |words: &[String]| first_writing(words, dialect);
        let judged = decide_statement(&words, target, &self.0.findings(&words), writing, dialect);
        Decided {
            run: self.0.run_of(&judged.passed),
            argv: Some(words),
            ..Decided::from(judged.decision)
        }
    }
}

impl<K: SqlKind> Kind for SqlService<K> {
    fn names(&self) -> &'static Names {
        self.0.names()
    }

    fn tool(&self) -> &'static Tool {
        self.0.tool()
    }

    fn definition(&self) -> Value {
        json!({
            "name": self.0.tool().name,
            "description": format!(
                "Run one SQL statement on a {} target the user opened. The statement is checked against the target's allowlist and logged; one statement only, without comments.",
                self.0.title()
            ),
            "inputSchema": {
                "type": "object",
                "required": ["target", "query"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "query": { "type": "string", "description": "One SQL statement" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        self.0.tool_bullet()
    }

    fn sample(&self) -> Vec<Object> {
        self.0.sample()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        connection::validate(entry, place, |entry| self.check_entry(entry, place, ctx))
    }

    /// The CA files, which no local target may reach, so that no agent can replace one.
    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        let files = entries.iter().filter_map(|target| text(target, "caFile"));
        files.map(str::to_owned).collect()
    }

    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String {
        let access = if read_only(target) { "read-only" } else { "read-write" };
        let tls = tls_text(target, bundle_of(target, extra_ca_bundle));
        format!("{}, {access}, {tls}", address(target))
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let printed = |password: &str| self.0.printed_forms(password);
            let inner = connection::inner_of(target, ctx.secrets, printed, ctx.tunnel.is_some())?;
            let mut opened = self
                .open_target(&inner.target, target.clone(), &inner.secrets, &ctx)
                .await?;
            opened.notes.extend(inner.notes);
            Ok(opened)
        })
    }

    /// The target as start recorded it; an empty block list is left out.
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let mut record = opened.target.clone();
        record.shift_remove("review");
        let block = record.shift_remove("block");
        let listed = |block: &Value| match block {
            Value::Array(rules) => !rules.is_empty(),
            Value::String(text) => !text.is_empty(),
            _ => false,
        };
        if let Some(block) = block.filter(listed) {
            record.insert("block".to_owned(), block);
        }
        for key in ["program", "family", "server"] {
            if let Some(value) = opened.extras.get(key) {
                record.insert(key.to_owned(), value.clone());
            }
        }
        record.insert("state".to_owned(), "up".into());
        if ctx.reviewed {
            record.insert("review".to_owned(), true.into());
        }
        record
    }

    fn down_message(&self, _session_target: &Object, _state: &str, _opened: &Opened) -> String {
        "the call service is not answering".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "the call service is back"
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(self.checkup(ctx))
    }

    fn decide(&self, target: &Object, input: &Value, _env: &Env) -> Decided {
        self.decide_call(target, input)
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let dialect = self.0.dialect();
        let allow = target.get("allow").and_then(Value::as_array);
        let rules: Vec<String> = allow
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut warnings = sql_rule_warnings(&rules, dialect).unwrap_or_default();
        warnings.extend(statement_field_warnings(
            target,
            |words| self.0.findings(words),
            |words| first_writing(words, dialect),
            dialect,
        ));
        warnings.extend(block_rule_warnings(target, dialect));
        Some(warnings)
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<spans::Places> {
        places(input, self.0.dialect())
    }

    fn agent_section(&self, session_target: &Object) -> String {
        let name = shown(session_target, "name");
        let description = session_target.get("description").filter(|d| js::is_truthy(d));
        let description = description.map_or_else(String::new, |d| format!(" - {}", js::to_text(d)));
        let allow = Allow::read(session_target.get("allow").unwrap_or(&Value::Null));
        let tool = self.0.tool().name;
        let mut lines = vec![
            format!("### {} target `{name}`{description}", self.0.title()),
            String::new(),
            format!("- Tool: `{tool}` with `target: \"{name}\"` and one SQL statement in `query`."),
            format!(
                "- Allowed statements: {}",
                allowlist::describe_allow(&allow.unwrap_or(Allow::Rules(Vec::new())))
            ),
        ];
        lines.extend(blocked_line(session_target));
        lines.push("- One statement of plain SQL: a `;` only at the very end, no comments, no backslash, no `$`, no prefixed strings such as `E'...'`. Quote a string with single quotes and double a quote inside it.".to_owned());
        lines.push("- In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name, a keyword such as `null`, or anything in brackets. `\\*` is the SQL star and `...` is the rest. Keywords and names are compared in lower case; a quoted string or name must match as written.".to_owned());
        lines.push(if read_only(session_target) {
            "- Read-only: the statement runs in a read-only transaction, and a statement that changes data or the schema is refused.".to_owned()
        } else {
            "- The user allowed changes on this target.".to_owned()
        });
        lines.extend(self.0.notes());
        lines.push("- The output stops at the output limit. The rights of the database user are the real limit of what a statement can do.".to_owned());
        if session_target.get("review") == Some(&Value::Bool(true)) {
            lines.push(shared::REVIEWED.to_owned());
        }
        lines.join("\n")
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some(CUT_HINT)
    }

    fn brokered(&self) -> bool {
        true
    }

    /// The statement the agent sent, as one argument; the password only in the child's environment. A call is never tried
    /// a second time.
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let printed = |password: &str| self.0.printed_forms(password);
            let tunnel = ctx.opened.tunnel.as_ref();
            let inner = connection::inner_of(target, ctx.secrets, printed, tunnel.is_some())
                .map_err(|_| connection::NO_CONNECTION.to_owned())?;
            let target: &Object = &inner.target;
            let through = through(tunnel);
            let statement = ctx.input.as_str().ok_or_else(|| statement_not_text().message)?;
            let opened = &ctx.opened.extras;
            let run = Run {
                password: password_of(target, &inner.secrets),
                timeout_ms: Some(millis(ctx.time_limit)),
                tunnel: through.as_ref().map(|t| (t.host.as_str(), t.port)),
                ca_bundle: text(opened, "caBundle"),
                decided: &decided.run,
                probe: false,
                startup_options: opened.get("startupOptions") != Some(&Value::Bool(false)),
            };
            let program = shown(target, "program");
            let output = ask(Ask {
                program: &program,
                env: ctx.env,
                invocation: self.0.invocation(target, statement, &run),
                timeout: ctx.time_limit,
                max_bytes: ctx.max_bytes,
                stop: ctx.stop.clone(),
            })
            .await
            .map_err(|error| js::system_error(&error, "spawn", &[&program]))?;
            Ok(Performed {
                exit_code: output.exit_code,
                stdout: output.stdout,
                stderr: output.stderr,
                http_status: None,
                timed_out: output.timed_out,
                truncated: output.truncated,
                cut_off: output.cut_off,
                own_stderr: false,
            })
        })
    }

    fn secrets(&self, target: &Object) -> Secrets {
        let password_env = target.get("passwordEnv").filter(|v| !v.is_null());
        let inner = Secrets {
            env: password_env.map(js::to_text).into_iter().collect(),
            ..Secrets::default()
        };
        connection::secrets(target, inner)
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        let printed = |password: &str| self.0.printed_forms(password);
        connection::hidden_forms(target, secrets, printed, || {
            password_of(target, secrets).map(printed).unwrap_or_default()
        })
    }

    fn shown_secrets(&self, target: &Object) -> Vec<String> {
        connection::shown_secrets(target)
    }

    fn value_problem(&self, target: &Object, secrets: &Env, tunnelled: bool) -> Option<String> {
        if !connection::from_secrets(target) {
            return None;
        }
        connection::connection_of(target, secrets, tunnelled).err()
    }

    // The client is a program, so a tunnel is a loopback listener; the service is the target's own host and port.
    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Listener
    }

    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> {
        let filled;
        let target = if target.contains_key("uriEnv") {
            filled = connection::connection_of(target, secrets, true)?.target;
            &filled
        } else {
            target
        };
        let port = target.get("port").filter(|port| !port.is_null());
        let port = port.map_or_else(|| self.0.default_port().to_string(), js::to_text);
        let Some(host) = text(target, "host") else {
            let kind = if target.get("host").is_some() {
                "null"
            } else {
                "undefined"
            };
            return Err(format!("Cannot read properties of {kind} (reading 'includes')"));
        };
        Ok(if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        })
    }

    fn tunnel_problem(&self, target: &Object) -> Option<String> {
        self.0.tunnel_problem(target)
    }

    fn tunnel_checks_certificate(&self, target: &Object) -> bool {
        self.0.checks_certificate() && text(target, "tls") == Some("verify")
    }
}
