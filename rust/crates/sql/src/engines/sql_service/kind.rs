//! The kind that postgres and mysql are (`sqlServiceKind`, wrapped by `withConnection`): what differs per server is a
//! `SqlKind`.

use super::client::{Failure, ServerAsked, no_tls_failure, one_of, tls_failure};
use super::decide::{
    block_rule_warnings, blocked_line, blocked_statement, check_read_only, check_sql_allow, check_sql_block,
    decide_statement, first_writing, statement_field_warnings, thrown,
};
use super::relay::{self, Choice};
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
use std::borrow::Cow;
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
/// The time limit of the question at open; one that ends at it opens the target.
const TLS_CHECK: Duration = Duration::from_secs(5);
/// The line of the agent notes about the text of a statement, for a kind that gives none.
pub const TEXT_LINE: &str = "- One statement of plain SQL: a `;` only at the very end, no comments, no backslash, no `$`, no prefixed strings such as `E'...'`. Quote a string with single quotes and double a quote inside it.";
/// The values of tls with which no TLS failure is looked for: prefer checks nothing, and off, which a kind may give an
/// entry that names none, uses no TLS.
const UNCHECKED_TLS: [&str; 2] = ["prefer", "off"];

/// The values of tls a kind takes, and the mode of an entry that names none, or names a caFile.
#[derive(Debug, Clone, Copy)]
pub struct Tls {
    pub modes: &'static [&'static str],
    pub by_default: &'static str,
    pub with_ca_file: &'static str,
}

/// Those of postgres and mysql.
pub const TLS: Tls = Tls {
    modes: &["verify", "require", "prefer"],
    by_default: "prefer",
    with_ca_file: "verify",
};

/// Asks the database one statement as the question at open is asked, for `SqlKind::at_open`. A run that could not be
/// made gives a result without an exit code.
pub trait Ask: Sync {
    fn ask<'a>(&'a self, statement: &'a str, time: Duration) -> Boxed<'a, Output>;
}

/// The server's line of the answer to the question at open: the second one, after the name of the column.
pub fn second_line(stdout: &str) -> Option<&str> {
    stdout.split('\n').nth(1).map(js::trim)
}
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
    /// The host and port of the relay of this run, where the client connects without TLS.
    pub relay: Option<(&'a str, u16)>,
}

/// How the client is called for one statement.
#[derive(Default)]
pub struct Invocation {
    pub fixed_args: Vec<String>,
    pub words: Vec<String>,
    pub child_env: Env,
    pub folder_paths: &'static [(&'static str, &'static str)],
    /// The text of the standard input of the client; without it standard input is empty.
    pub input: Option<Vec<u8>>,
    /// Private files of the folder of the call, `(name, text)`.
    pub files: Vec<(&'static str, String)>,
}

/// What a server says about the client program, at open and for the doctor check.
pub struct ClientCheck<'a> {
    pub target: &'a Object,
    pub program: &'a str,
    pub env: &'a Env,
    pub stop: watch::Receiver<bool>,
    pub tunnelled: bool,
    pub secrets: &'a Env,
}

/// What differs between the kinds on this one. A method with a body is one that a kind may choose; its body is what
/// postgres and mysql take.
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
    /// The server that the second line of the answer to the question at open names.
    fn server_of(&self, _value: &str) -> Option<&'static str> {
        None
    }
    /// The server that the whole answer names.
    fn server_in(&self, stdout: &str) -> Option<&'static str> {
        self.server_of(second_line(stdout).unwrap_or_default())
    }
    /// The question at open.
    fn version_query(&self) -> &'static str {
        "select version()"
    }
    /// The statement of the doctor check.
    fn doctor_query(&self) -> &'static str {
        "select 1"
    }
    /// The field that holds the database.
    fn database_key(&self) -> &'static str {
        "database"
    }
    /// The value of that field; `Value::Null` for a kind whose entry may leave it out.
    fn check_database(&self, value: Option<&Value>, at: &str) -> Checked<Value> {
        check_db_name(value, at).map(Value::from)
    }
    /// The user name, of the entry and of userEnv.
    fn check_user(&self, value: Option<&Value>, at: &str) -> Checked<String> {
        check_db_name(value, at)
    }
    fn tls(&self) -> Tls {
        TLS
    }
    /// False for a server that has no read-only setting at all.
    fn read_only_setting(&self) -> bool {
        true
    }
    /// The text of a failed run that says why, for the TLS failures and the doctor check.
    fn error_text<'a>(&self, result: &'a Output) -> Cow<'a, str> {
        Cow::Borrowed(&result.stderr)
    }
    /// The word that writes, which a read-only target refuses.
    fn writing(&self, words: &[String]) -> Option<String> {
        first_writing(words, self.dialect())
    }
    /// The line of the agent notes about the text of a statement.
    fn text_line(&self, _target: &Object) -> String {
        TEXT_LINE.to_owned()
    }
    /// A failed run whose reason the kind knows; it goes before the TLS failures.
    fn open_failure(&self, _result: &Output, _target: &Object) -> Option<Failure> {
        None
    }
    /// What the kind asks the database, after the question at open, of a target that opens. What it gives is kept on the
    /// opened entry and its record as `kept`, where `decide` finds it. A reconnect asks again.
    fn at_open<'a>(&'a self, _ask: &'a dyn Ask, _target: &'a Object) -> Boxed<'a, Option<Value>> {
        Box::pin(async { None })
    }
    /// Whether a finished run passed, from what the client printed; None for a kind that goes by the exit code.
    fn passed(&self, _exit_code: i32, _stdout: &str, _stderr: &str) -> Option<bool> {
        None
    }
    /// The output that is shown, of every run.
    fn clean_stdout(&self, stdout: String) -> String {
        stdout
    }
    /// The password as a script or a file of the client writes it, hidden as the password is.
    fn written_forms(&self, _password: &str) -> Vec<String> {
        Vec::new()
    }
    /// The client of this target cannot check a certificate: its run gets a relay (`Run::relay`).
    fn relay(&self, _target: &Object) -> bool {
        false
    }
    /// For a server that asks the relay for a second TLS handshake: what it does with the first bytes of a session.
    fn second_handshake(&self) -> Option<fn(&[u8]) -> Choice> {
        None
    }
    /// Variables of the client that point into the folder of the program; the invocation's own win.
    fn program_env(&self, _folder: &str) -> Env {
        Env::new()
    }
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
    fn doctor_advice<'a>(&'a self, _check: ClientCheck<'a>, _result: &'a Output) -> Boxed<'a, Option<String>> {
        Box::pin(async { None })
    }
    /// The password as a reply of this client can show it, where that is not the password as it is.
    fn printed_forms(&self, password: &str) -> Vec<String>;
    fn notes(&self) -> Vec<String>;
    fn tunnel_problem(&self, _target: &Object) -> Option<String> {
        None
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

/// TLS is the owner's choice, never required: left out, it is the default of the kind, and another default when the
/// entry names a caFile.
fn check_tls(entry: &Object, place: &str, choice: Tls) -> Checked<String> {
    let Some(tls) = entry.get("tls") else {
        let tls = if entry.contains_key("caFile") {
            choice.with_ca_file
        } else {
            choice.by_default
        };
        return Ok(tls.to_owned());
    };
    match tls.as_str().filter(|tls| choice.modes.contains(tls)) {
        Some(tls) => Ok(tls.to_owned()),
        None => refuse(format!("{place}: tls: must be {}", one_of(choice.modes))),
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

fn address(target: &Object, database_key: &str) -> String {
    connection::named_address(target, database_key).unwrap_or_else(|| {
        format!(
            "{}@{}:{}/{}",
            shown(target, "user"),
            shown(target, "host"),
            shown(target, "port"),
            shown(target, database_key)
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
struct RunOf<'a> {
    target: &'a Object,
    program: &'a str,
    env: &'a Env,
    tunnel: Option<&'a Through>,
    time: Duration,
    max_bytes: usize,
    stop: watch::Receiver<bool>,
    kill_at_limit: bool,
}

/// What a run gave. `no_tls`: the relay found that the server offers no TLS, so nothing was started.
struct Ran {
    output: Output,
    no_tls: bool,
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The folder of a program, behind its links; of its path as it is when it cannot be found.
fn folder_of(program: &str) -> String {
    let real = std::fs::canonicalize(program).map(|real| real.to_string_lossy().into_owned());
    js::path::dirname(real.as_deref().unwrap_or(program))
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

/// The questions of `at_open`, asked as the question at open is.
struct Asker<'a, K> {
    service: &'a SqlService<K>,
    asked: AskServer<'a>,
    startup_options: bool,
}

impl<K: SqlKind> Ask for Asker<'_, K> {
    fn ask<'a>(&'a self, statement: &'a str, time: Duration) -> Boxed<'a, Output> {
        Box::pin(async move {
            let ran = self
                .service
                .question(&self.asked, statement, self.startup_options, true, time)
                .await;
            ran.map(|ran| ran.output).unwrap_or_default()
        })
    }
}

impl<K: SqlKind> SqlService<K> {
    /// The password as a reply can show it, and as the script or a file of the client holds it.
    fn forms(&self, password: &str) -> Vec<String> {
        let mut forms = self.0.printed_forms(password);
        forms.extend(self.0.written_forms(password));
        forms
    }

    fn startup_refused(&self, result: &Output) -> bool {
        result.exit_code != Some(0) && !result.timed_out && self.0.startup_refused(&result.stderr)
    }

    /// One run as the invocation of the kind makes it, with its input, its files and the variables of the folder of the
    /// program. A target for which the kind says so gets a relay of the run, which counts in the time limit and is closed
    /// with it; a relay that fails gives the result of a client that failed, and nothing starts. The result is the one of
    /// the run as the kind reads it (`as_read`).
    async fn run_made(
        &self,
        run: RunOf<'_>,
        invoke: impl FnOnce(Option<(&str, u16)>) -> Invocation,
    ) -> std::io::Result<Ran> {
        let began = std::time::Instant::now();
        let relayed = if self.0.relay(run.target) {
            let port = run.target.get("port").and_then(Value::as_u64);
            let port = port.and_then(|port| u16::try_from(port).ok()).unwrap_or_default();
            let host = shown(run.target, "host");
            let (address, port) = run.tunnel.map_or((host.as_str(), port), |t| (t.host.as_str(), t.port));
            let ca_file = text(run.target, "caFile");
            let server = relay::Server {
                address,
                port,
                name: &host,
                checked: text(run.target, "tls") != Some("require"),
                ca_file,
                second_handshake: self.0.second_handshake(),
                time: run.time,
                stop: run.stop.clone(),
            };
            match relay::open(server).await {
                Ok(open) => Some(open),
                Err(failed) => return Ok(self.relay_failure(&failed, run.target)),
            }
        } else {
            None
        };
        let invocation = invoke(relayed.as_ref().map(|open| (relay::HOST, open.port())));
        let mut child_env = self.0.program_env(&folder_of(run.program));
        child_env.extend(invocation.child_env);
        let files: Vec<(&str, &str)> = invocation.files.iter().map(|(n, t)| (*n, t.as_str())).collect();
        let time = match relayed {
            None => run.time,
            Some(_) => run.time.saturating_sub(began.elapsed()).max(Duration::from_millis(1)),
        };
        let output = run_client(Client {
            program: run.program,
            fixed_args: &invocation.fixed_args,
            words: &invocation.words,
            env: run.env,
            child_env: &child_env,
            folder_paths: invocation.folder_paths,
            home_in_work_folder: false,
            timeout: time,
            max_bytes: run.max_bytes,
            stop: Some(run.stop),
            kill_at_limit: run.kill_at_limit,
            files: &files,
            input: invocation.input,
        })
        .await?;
        Ok(Ran {
            output: self.as_read(output),
            no_tls: false,
        })
    }

    /// The result of a run whose relay could not be opened: the reason as the error output, or the time limit.
    fn relay_failure(&self, failed: &relay::Failed, target: &Object) -> Ran {
        let (error, no_tls) = match failed {
            relay::Failed::TimedOut => (String::new(), false),
            relay::Failed::Refused { error, no_tls } => (error.clone(), *no_tls),
        };
        let stderr = if no_tls {
            let failure = no_tls_failure(target, self.0.tls().modes);
            format!("{}; {}", failure.error, failure.way_out)
        } else {
            error.clone()
        };
        Ran {
            output: Output {
                exit_code: (!error.is_empty()).then_some(1),
                stderr,
                timed_out: error.is_empty(),
                ..Output::default()
            },
            no_tls,
        }
    }

    /// A run that finished (the client ended on its own, not at the time limit, a stop or the output limit) gets the
    /// verdict of `passed`: the exit code is then 0 for one that passed, else the client's own, or 1 where that was 0.
    /// Then `clean_stdout` gives the output that is shown, of every run.
    fn as_read(&self, mut output: Output) -> Output {
        if let Some(code) = output.exit_code
            && !output.timed_out
            && !output.truncated
            && let Some(passed) = self.0.passed(code, &output.stdout, &output.stderr)
        {
            output.exit_code = Some(if passed {
                0
            } else if code == 0 {
                1
            } else {
                code
            });
        }
        output.stdout = self.0.clean_stdout(std::mem::take(&mut output.stdout));
        output
    }

    /// One run with the fixed settings of a question of ksproxy itself.
    async fn question(
        &self,
        asked: &AskServer<'_>,
        statement: &str,
        startup_options: bool,
        probe: bool,
        time: Duration,
    ) -> std::io::Result<Ran> {
        let empty = Object::new();
        let run = RunOf {
            target: asked.target,
            program: asked.program,
            env: asked.env,
            tunnel: asked.tunnel.as_ref(),
            time,
            max_bytes: DOCTOR_MAX_BYTES,
            stop: asked.stop.clone(),
            // Not at open: no timer of Node kills these first.
            kill_at_limit: !probe,
        };
        self.run_made(run, |relay| {
            let run = Run {
                password: password_of(asked.target, asked.secrets),
                timeout_ms: Some(millis(time)),
                tunnel: asked.tunnel.as_ref().map(|t| (t.host.as_str(), t.port)),
                ca_bundle: asked.ca_bundle,
                decided: &empty,
                probe,
                startup_options,
                relay,
            };
            self.0.invocation(asked.target, statement, &run)
        })
        .await
    }

    /// Why a failed run skips the target: the failure that the kind names, else that of TLS, or None.
    fn failure_of(
        &self,
        ran: &Ran,
        target: &Object,
        ca_bundle: Option<&str>,
        forward: Option<&str>,
    ) -> Option<Failure> {
        self.0.open_failure(&ran.output, target).or_else(|| {
            let modes = self.0.tls().modes;
            if ran.no_tls {
                return Some(no_tls_failure(target, modes));
            }
            if UNCHECKED_TLS.contains(&text(target, "tls").unwrap_or_default()) {
                return None;
            }
            let error = self.0.error_text(&ran.output);
            tls_failure(&error, target, ca_bundle, forward, self.0.database_key(), modes)
        })
    }

    /// The question at open, asked once for every tls mode; once more without the startup options when a pooler refuses
    /// them. A failure that is not about TLS, a client that could not run, the time limit and a stop give neither failure
    /// nor server, so the target opens as before.
    async fn ask_server(&self, asked: &AskServer<'_>) -> ServerAsked {
        let mut out = ServerAsked::default();
        let query = self.0.version_query();
        let mut ran = self.question(asked, query, true, true, TLS_CHECK).await;
        if ran.as_ref().is_ok_and(|ran| self.startup_refused(&ran.output)) {
            out.no_startup_options = true;
            ran = self.question(asked, query, false, true, TLS_CHECK).await;
        }
        let Ok(ran) = ran else { return out };
        if ran.output.timed_out {
        } else if ran.output.exit_code == Some(0) {
            out.server = self.0.server_in(&ran.output.stdout);
        } else {
            let forward = asked.tunnel.as_ref().and_then(|t| t.forward.as_deref());
            out.failure = self.failure_of(&ran, asked.target, asked.ca_bundle, forward);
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
                secrets,
            })
            .await;
        let mut filled = target.clone();
        let asked = match &family {
            Ok(family) => {
                if let Some(family) = family {
                    filled.insert("family".to_owned(), family.clone().into());
                }
                let asked = AskServer {
                    target: &filled,
                    program: &program,
                    env: ctx.env,
                    secrets,
                    stop: ctx.stop.clone(),
                    tunnel: through(ctx.tunnel.as_ref()),
                    ca_bundle,
                };
                self.ask_server(&asked).await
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
        let asker = Asker {
            service: self,
            asked: AskServer {
                target: &filled,
                program: &program,
                env: ctx.env,
                secrets,
                stop: ctx.stop.clone(),
                tunnel: through(ctx.tunnel.as_ref()),
                ca_bundle,
            },
            startup_options: !asked.no_startup_options,
        };
        let kept = self.0.at_open(&asker, &filled).await;
        let mut extras = Object::new();
        extras.insert("program".to_owned(), program.clone().into());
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
        if let Some(kept) = kept {
            extras.insert("kept".to_owned(), kept);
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
            |value, at| self.0.check_user(value, at),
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
        for key in ["server", "kept"] {
            if let Some(value) = opened.get(key) {
                target.insert(key.to_owned(), value.clone());
            }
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
                    secrets: &inner.secrets,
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
        let query = self.0.doctor_query();
        let mut ran = self
            .question(&asked, query, startup_options, false, ctx.time_limit)
            .await;
        if startup_options && ran.as_ref().is_ok_and(|ran| self.startup_refused(&ran.output)) {
            ran = self.question(&asked, query, false, false, ctx.time_limit).await;
        }
        let ran = match ran {
            Ok(ran) => ran,
            Err(error) => return not_ok(js::system_error(&error, "spawn", &[&program]), None),
        };
        let failed = ran.output.exit_code != Some(0) && !ran.output.timed_out;
        let forward = asked.tunnel.as_ref().and_then(|t| t.forward.as_deref());
        if let Some(failure) = failed
            .then(|| self.failure_of(&ran, &target, ca_bundle, forward))
            .flatten()
        {
            return not_ok(failure.error, Some(failure.way_out));
        }
        let result = ran.output;
        // Without the password the JavaScript throws here, which ksproxy doctor reports with this text.
        let Some(password) = password_of(&target, &inner.secrets) else {
            return not_ok("the check failed".to_owned(), None);
        };
        let hidden = doctor::hidden_of(inner.secrets.values().map(String::as_str), &self.forms(password));
        let stopped = *ctx.stop.borrow();
        let error = self.0.error_text(&result);
        let checked = doctor::Checked {
            exit_code: result.exit_code,
            stdout: &result.stdout,
            stderr: &error,
            timed_out: result.timed_out,
            reason: None,
        };
        let verdict = client_verdict(
            &checked,
            self.0.names().word,
            &|_| Some(format!("{query} answered")),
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
                secrets: &inner.secrets,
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
        let database_key = self.0.database_key();
        let base = BASE_KEYS
            .iter()
            .map(|&key| if key == "database" { database_key } else { key });
        let keys: Vec<&str> = base.chain(self.0.extra_keys().iter().copied()).collect();
        check_keys(entry, &keys, place)?;
        let host = check_db_host(entry.get("host"), place)?;
        let port = check_integer(
            entry.get("port"),
            self.0.default_port().into(),
            1,
            65535,
            &format!("{place}: port"),
        )?;
        let database = self
            .0
            .check_database(entry.get(database_key), &format!("{place}: {database_key}"))?;
        let user = self.0.check_user(entry.get("user"), &format!("{place}: user"))?;
        let password_env = check_secret_variable(
            entry.get("passwordEnv").unwrap_or(&Value::Null),
            &format!("{place}: passwordEnv"),
            "the password",
        )?;
        let read_only = check_read_only(entry.get("readOnly"), place)?;
        let tls = check_tls(entry, place, self.0.tls())?;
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
        put(database_key, database);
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
        let writing = |words: &[String]| self.0.writing(words);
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
        let reads = (self.0.names().key, self.0.database_key());
        connection::validate(entry, place, reads, |entry| self.check_entry(entry, place, ctx))
    }

    /// The CA files, which no local target may reach, so that no agent can replace one.
    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        let files = entries.iter().filter_map(|target| text(target, "caFile"));
        files.map(str::to_owned).collect()
    }

    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String {
        let access = if read_only(target) { "read-only" } else { "read-write" };
        // Nothing of TLS for a target that uses none.
        let tls = match text(target, "tls") {
            Some("off") => String::new(),
            _ => format!(", {}", tls_text(target, bundle_of(target, extra_ca_bundle))),
        };
        format!("{}, {access}{tls}", address(target, self.0.database_key()))
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let printed = |password: &str| self.0.printed_forms(password);
            let user = |value: Option<&Value>, at: &str| self.0.check_user(value, at);
            let inner = connection::inner_of(target, ctx.secrets, printed, ctx.tunnel.is_some(), user)?;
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
        for key in ["program", "family", "server", "kept"] {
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
            |words| self.0.writing(words),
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
        lines.push(self.0.text_line(session_target));
        lines.push("- In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name, a keyword such as `null`, or anything in brackets. `\\*` is the SQL star and `...` is the rest. Keywords and names are compared in lower case; a quoted string or name must match as written.".to_owned());
        lines.push(if read_only(session_target) {
            let setting = if self.0.read_only_setting() {
                "the statement runs in a read-only transaction, and "
            } else {
                ""
            };
            format!("- Read-only: {setting}a statement that changes data or the schema is refused.")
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
            let user = |value: Option<&Value>, at: &str| self.0.check_user(value, at);
            let inner = connection::inner_of(target, ctx.secrets, printed, tunnel.is_some(), user)
                .map_err(|_| connection::NO_CONNECTION.to_owned())?;
            let target: &Object = &inner.target;
            let through = through(tunnel);
            let statement = ctx.input.as_str().ok_or_else(|| statement_not_text().message)?;
            let opened = &ctx.opened.extras;
            let program = shown(target, "program");
            let run = RunOf {
                target,
                program: &program,
                env: ctx.env,
                tunnel: through.as_ref(),
                time: ctx.time_limit,
                max_bytes: ctx.max_bytes,
                stop: ctx.stop.clone(),
                kill_at_limit: true,
            };
            let ran = self
                .run_made(run, |relay| {
                    let run = Run {
                        password: password_of(target, &inner.secrets),
                        timeout_ms: Some(millis(ctx.time_limit)),
                        tunnel: through.as_ref().map(|t| (t.host.as_str(), t.port)),
                        ca_bundle: text(opened, "caBundle"),
                        decided: &decided.run,
                        probe: false,
                        startup_options: opened.get("startupOptions") != Some(&Value::Bool(false)),
                        relay,
                    };
                    self.0.invocation(target, statement, &run)
                })
                .await
                .map_err(|error| js::system_error(&error, "spawn", &[&program]))?;
            let output = ran.output;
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
            password_of(target, secrets)
                .map(|password| self.forms(password))
                .unwrap_or_default()
        })
    }

    fn shown_secrets(&self, target: &Object) -> Vec<String> {
        connection::shown_secrets(target)
    }

    fn value_problem(&self, target: &Object, secrets: &Env, tunnelled: bool) -> Option<String> {
        if !connection::from_secrets(target) {
            return None;
        }
        let user = |value: Option<&Value>, at: &str| self.0.check_user(value, at);
        connection::connection_with(target, secrets, tunnelled, user).err()
    }

    // The client is a program, so a tunnel is a loopback listener; the service is the target's own host and port.
    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Listener
    }

    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> {
        let filled;
        let target = if target.contains_key("uriEnv") {
            let user = |value: Option<&Value>, at: &str| self.0.check_user(value, at);
            filled = connection::connection_with(target, secrets, true, user)?.target;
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
}
