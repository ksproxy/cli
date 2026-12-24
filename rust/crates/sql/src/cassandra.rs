//! src/kinds/cassandra/index.js: Cassandra through cqlsh. It is the shared SQL kind with a decision, an opening line and
//! warnings of its own, so `Cassandra` asks `SqlService` for all the rest.

use crate::engines::sql::{Dialect, Finding, read_statement, rule_statement, split_rule};
use crate::engines::sql_service::{
    ClientCheck, Failure, Invocation, Run, SqlKind, SqlService, Tls, blocked_statement, check_db_name, shown,
};
use ksp_base::allowlist::{self, Allow, Decision, Refusal, Refused};
use ksp_base::checks::Checked;
use ksp_base::command::{Client, run_client};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths, shared, spans};
use serde_json::{Value, json};
use std::time::Duration;

/// The first words that pass on a read-only target; the server has no read-only setting.
const READ_WORDS: [&str; 4] = ["select", "list", "describe", "desc"];
/// The commands of cqlsh itself: they read and write files of this machine, change how cqlsh runs or open a debugger.
pub const CQLSH_COMMANDS: [&str; 21] = [
    "capture",
    "clear",
    "cls",
    "copy",
    "debug",
    "elapsed",
    "exit",
    "quit",
    "expand",
    "help",
    "?",
    "history",
    "login",
    "paging",
    "serial",
    "consistency",
    "show",
    "source",
    "tracing",
    "unicode",
    "use",
];
/// The line cqlsh prints first when its build is older than the server.
const VERSION_WARNING: &str = "WARNING: cqlsh was built against ";
const HELP_TIME: Duration = Duration::from_secs(10);
const HELP_MAX_BYTES: usize = 65536;
const CQL_LINE: &str = "- One statement of CQL: a `;` only at the very end, no comments. Quote a string with single quotes and double a quote inside it, or write it between `$$`.";
const NO_KEYSPACE: &str = "- This target has no keyspace: write a table as keyspace.table.";
const NOTES: &str = "- The statement is CQL on one line. On a read-only target its first word is SELECT, LIST, DESCRIBE or DESC. The commands of cqlsh, such as COPY, SOURCE, USE and CONSISTENCY, are always refused.";
const NEVER_ALLOWS: &str = "this rule never allows anything";
const ALWAYS_REFUSED: &str = "a command of cqlsh is always refused";

/// Python's `str.strip()` takes these; the credentials file strips a value with it.
fn python_space(c: char) -> bool {
    (js::is_space(c) && c != '\u{feff}') || matches!(c, '\x1c'..='\x1f' | '\u{85}')
}

fn unwritable(password: &str) -> bool {
    password.starts_with(python_space) || password.ends_with(python_space) || password.contains(['\r', '\n'])
}

/// The keyspace, when the entry names one: it is `null` when it does not.
fn keyspace(target: &Object) -> Option<String> {
    (target.get("keyspace") != Some(&Value::Null)).then(|| shown(target, "keyspace"))
}

/// cqlsh with fixed options, the statement as one line of standard input with its ";", and the login in a private file
/// of the folder of the call. HOME is that folder, so cqlsh reads and moves no file of the real home. With tls ksproxy
/// makes the connection (relay) and cqlsh talks plain to a local port; else it connects to the tunnel, or to the server.
pub fn cqlsh_invocation(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
    let (host, port) = run.relay.or(run.tunnel).map_or_else(
        || (shown(target, "host"), shown(target, "port")),
        |(host, port)| (host.to_owned(), port.to_string()),
    );
    let seconds = run.timeout_ms.unwrap_or_default().div_ceil(1000).to_string();
    let mut fixed: Vec<String> = [
        "--cqlshrc",
        "cqlshrc",
        "--credentials",
        "credentials",
        "--no-color",
        "--disable-history",
        "--connect-timeout",
        "5",
        "--request-timeout",
    ]
    .map(str::to_owned)
    .to_vec();
    fixed.push(seconds);
    if let Some(keyspace) = keyspace(target) {
        fixed.extend(["-k".to_owned(), keyspace]);
    }
    fixed.extend([host, port]);
    let end = if js::trim_end(statement).ends_with(';') {
        ""
    } else {
        ";"
    };
    let user = shown(target, "user");
    let password = run.password.unwrap_or("undefined");
    Invocation {
        fixed_args: fixed,
        folder_paths: &[("HOME", ".")],
        input: Some(format!("{statement}{end}\n").into_bytes()),
        files: vec![
            ("cqlshrc", String::new()),
            (
                "credentials",
                format!("[plain_text_auth]\nusername = {user}\npassword = {password}\n"),
            ),
        ],
        ..Invocation::default()
    }
}

/// What open checks before it connects: a password the credentials file can hold, and that the program is the cqlsh of
/// Cassandra, which alone of the two has --disable-history.
async fn check_cqlsh(check: ClientCheck<'_>) -> Result<Option<String>, Failure> {
    let failure = |error: String, way_out: String| Err(Failure { error, way_out });
    let password = check.secrets.get(&shown(check.target, "passwordEnv"));
    if password.is_some_and(|password| unwritable(password)) {
        return failure(
            "the password starts or ends with a space or holds a line end, which the credentials file of cqlsh cannot hold"
                .to_owned(),
            "change the password of the user".to_owned(),
        );
    }
    let program = check.program;
    let help = run_client(Client {
        program,
        fixed_args: &[],
        words: &["--help".to_owned()],
        env: check.env,
        child_env: &Env::new(),
        folder_paths: &[("HOME", ".")],
        home_in_work_folder: false,
        timeout: HELP_TIME,
        max_bytes: HELP_MAX_BYTES,
        stop: Some(check.stop),
        kill_at_limit: false,
        files: &[],
        input: None,
    })
    .await;
    let help = match help {
        Ok(help) if help.exit_code == Some(0) => help,
        _ => {
            return failure(
                format!("could not run {program} --help"),
                format!("ksproxy reads the help of cqlsh to know which program it is; check that {program} runs"),
            );
        }
    };
    if !help.stdout.contains("--disable-history") {
        return failure(
            "this cqlsh is not the one of Apache Cassandra: its --help has no --disable-history".to_owned(),
            "ksproxy runs the cqlsh of Apache Cassandra, for ScyllaDB too, not scylla-cqlsh: install it, or name it in KSPROXY_CQLSH"
                .to_owned(),
        );
    }
    Ok(None)
}

/// What Python's repr writes for the control characters that cqlsh escapes.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\0'..='\x1f' | '\x7f'..='\u{a0}' => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            _ => out.push(c),
        }
    }
    out
}

/// A value as cqlsh prints it where that is not the value itself: a backslash doubled, a control character as an escape,
/// and inside a collection a "'" doubled. The value is taken as it is, and as JSON writes it, for a row of SELECT JSON.
pub fn cqlsh_forms(value: &str) -> Vec<String> {
    let mut texts = vec![value.to_owned()];
    texts.extend(shared::json_forms(&[value]));
    let mut forms: Vec<String> = Vec::new();
    for text in texts {
        let doubled = text.replace('\\', "\\\\");
        for form in [doubled.clone(), doubled.replace('\'', "''")] {
            let form = escaped(&form);
            if form != value && !forms.contains(&form) {
                forms.push(form);
            }
        }
    }
    forms
}

/// The refusal that the kind adds to those of the SQL kinds, on every target, for the words of a statement, or None: a
/// first word that is a command of cqlsh or not a word of letters.
fn own_refusal(words: &[String]) -> Option<Refusal> {
    // Without a word, the JavaScript tests the text "undefined", which is letters.
    let first = words.first()?;
    if CQLSH_COMMANDS.contains(&first.as_str()) {
        return Some(Refusal::new(
            format!("\"{first}\" is a command of cqlsh, not CQL"),
            "client command",
        ));
    }
    let letters = !first.is_empty() && first.bytes().all(|b| b.is_ascii_lowercase());
    (!letters).then(|| Refusal::new("a cql statement must start with a word of letters", "invalid statement"))
}

struct Cql;

const NAMES: Names = Names {
    key: "cassandra",
    flag: None,
    label: "cass",
    word: "cassandra",
    noun: "cassandra target",
    count_noun: "cassandra target(s)",
};

const TOOL: Tool = Tool {
    name: "cassandra_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

impl SqlKind for Cql {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn title(&self) -> &'static str {
        "Cassandra"
    }

    fn tool_bullet(&self) -> &'static str {
        "- `cassandra_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a Cassandra target."
    }

    fn dialect(&self) -> Dialect {
        Dialect::Cql
    }

    fn default_port(&self) -> u16 {
        9042
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "events-db",
            "host": "db.internal",
            "port": 9042,
            "keyspace": "events",
            "user": "agent_ro",
            "passwordEnv": "EVENTS_DB_PASSWORD",
            "description": "events keyspace, read-only",
            "allow": ["select \\* from clicks where day = *", "describe tables"],
        });
        match sample {
            Value::Object(entry) => vec![entry],
            _ => Vec::new(),
        }
    }

    fn findings(&self, _words: &[String]) -> Vec<Finding> {
        Vec::new()
    }

    fn program(&self, _target: &Object, env: &Env) -> String {
        paths::cqlsh_bin(env)
    }

    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        cqlsh_invocation(target, statement, run)
    }

    fn version_query(&self) -> &'static str {
        "select release_version from system.local"
    }

    fn doctor_query(&self) -> &'static str {
        "select release_version from system.local"
    }

    fn database_key(&self) -> &'static str {
        "keyspace"
    }

    fn check_database(&self, value: Option<&Value>, at: &str) -> Checked<Value> {
        match value {
            None => Ok(Value::Null),
            Some(value) => check_db_name(Some(value), at).map(Value::from),
        }
    }

    fn tls(&self) -> Tls {
        Tls {
            modes: &["verify", "require"],
            by_default: "off",
            with_ca_file: "verify",
        }
    }

    fn relay(&self, target: &Object) -> bool {
        target.get("tls").and_then(Value::as_str) != Some("off")
    }

    fn read_only_setting(&self) -> bool {
        false
    }

    fn writing(&self, words: &[String]) -> Option<String> {
        let first = words.first()?;
        (!READ_WORDS.contains(&first.as_str())).then(|| first.clone())
    }

    fn text_line(&self, target: &Object) -> String {
        match keyspace(target) {
            Some(_) => CQL_LINE.to_owned(),
            None => format!("{CQL_LINE}\n{NO_KEYSPACE}"),
        }
    }

    fn clean_stdout(&self, stdout: String) -> String {
        match stdout
            .strip_prefix(VERSION_WARNING)
            .and_then(|rest| rest.split_once('\n'))
        {
            Some((_, rest)) => rest.to_owned(),
            None => stdout,
        }
    }

    fn not_holding(&self) -> &'static [&'static str] {
        &[]
    }

    fn client_family<'a>(&'a self, check: ClientCheck<'a>) -> Boxed<'a, Result<Option<String>, Failure>> {
        Box::pin(check_cqlsh(check))
    }

    fn printed_forms(&self, password: &str) -> Vec<String> {
        cqlsh_forms(password)
    }

    fn notes(&self) -> Vec<String> {
        vec![NOTES.to_owned()]
    }
}

const SERVICE: SqlService<Cql> = SqlService(Cql);

/// The kind `cassandra`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cassandra;

/// The warnings of a rule that `own_refusal` refuses whatever the target says.
fn own_warnings(target: &Object) -> Vec<String> {
    let Ok(allow) = Allow::read(target.get("allow").unwrap_or(&Value::Null)) else {
        return Vec::new();
    };
    allowlist::field_warnings(&allow, |_, rule, _| {
        let words = rule_statement(&split_rule(rule, Dialect::Cql).unwrap_or_default());
        let Some(refusal) = own_refusal(&words) else {
            return Decision::Allowed {
                rule: rule.to_owned(),
                trace: None,
            };
        };
        let needs = if refusal.short == "client command" {
            ALWAYS_REFUSED.to_owned()
        } else {
            refusal.reason.clone()
        };
        Decision::Refused(Refused {
            reason: refusal.reason,
            short: refusal.short,
            unmatched: false,
            blocked: false,
            needs: Some(needs),
            trace: None,
        })
    })
}

impl Kind for Cassandra {
    fn names(&self) -> &'static Names {
        SERVICE.names()
    }

    fn tool(&self) -> &'static Tool {
        SERVICE.tool()
    }

    fn definition(&self) -> Value {
        SERVICE.definition()
    }

    fn tool_bullet(&self) -> &'static str {
        SERVICE.tool_bullet()
    }

    fn sample(&self) -> Vec<Object> {
        SERVICE.sample()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        SERVICE.validate(entry, place, ctx)
    }

    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        SERVICE.secret_files(entries)
    }

    /// That of the SQL kinds, without a keyspace that the entry does not name.
    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String {
        let line = SERVICE.opening_message(target, extra_ca_bundle);
        if keyspace(target).is_some() {
            return line;
        }
        let port = shown(target, "port");
        line.replacen(&format!(":{port}/null,"), &format!(":{port},"), 1)
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move { SERVICE.open(target, ctx).await })
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        SERVICE.record(opened, ctx)
    }

    fn down_message(&self, session_target: &Object, state: &str, opened: &Opened) -> String {
        SERVICE.down_message(session_target, state, opened)
    }

    fn back_message(&self) -> &'static str {
        SERVICE.back_message()
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move { SERVICE.doctor(ctx).await })
    }

    /// The decision of the SQL kinds, with `own_refusal` before the rules and after the reader and the block list.
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        let words = input
            .as_str()
            .and_then(|statement| read_statement(statement, Dialect::Cql).ok());
        if let Some(words) = words
            && let Some(refusal) = own_refusal(&words)
            && blocked_statement(&words, target, Dialect::Cql).is_none()
        {
            let decision = match Allow::read(target.get("allow").unwrap_or(&Value::Null)) {
                Ok(allow) => allowlist::decide_named(&words, &allow, |_, _, _| {
                    Some(allowlist::with_at(refusal.clone(), vec![0], None))
                }),
                Err(error) => Decision::Refused(Refused {
                    reason: error.clone(),
                    short: error,
                    unmatched: false,
                    blocked: false,
                    needs: None,
                    trace: None,
                }),
            };
            return Decided {
                argv: Some(words),
                ..Decided::from(decision)
            };
        }
        SERVICE.decide(target, input, env)
    }

    /// Those of the SQL kinds; for a rule whose statements `own_refusal` refuses whatever the target says, the warning
    /// names that, in place of one that asks for "readOnly": false. A rule of "..." alone allows other statements too.
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let own = own_warnings(target);
        let never: Vec<String> = own
            .iter()
            .filter_map(|warning| warning.split_once(':'))
            .map(|(rule, _)| format!("{rule}: {NEVER_ALLOWS}"))
            .collect();
        let mut warnings = SERVICE.rule_warnings(target).unwrap_or_default();
        warnings.retain(|warning| !never.iter().any(|start| warning.starts_with(start)));
        warnings.extend(own);
        Some(warnings)
    }

    fn has_word_places(&self) -> bool {
        SERVICE.has_word_places()
    }

    fn word_places(&self, input: &Value) -> Option<spans::Places> {
        SERVICE.word_places(input)
    }

    fn agent_section(&self, session_target: &Object) -> String {
        SERVICE.agent_section(session_target)
    }

    fn cut_hint(&self) -> Option<&'static str> {
        SERVICE.cut_hint()
    }

    fn brokered(&self) -> bool {
        SERVICE.brokered()
    }

    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move { SERVICE.perform(target, decided, ctx).await })
    }

    fn secrets(&self, target: &Object) -> Secrets {
        SERVICE.secrets(target)
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        SERVICE.hidden_forms(target, secrets)
    }

    fn shown_secrets(&self, target: &Object) -> Vec<String> {
        SERVICE.shown_secrets(target)
    }

    fn value_problem(&self, target: &Object, secrets: &Env, tunnelled: bool) -> Option<String> {
        SERVICE.value_problem(target, secrets, tunnelled)
    }

    fn tunnel_way(&self) -> TunnelWay {
        SERVICE.tunnel_way()
    }

    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> {
        SERVICE.tunnel_to(target, secrets)
    }

    fn tunnel_problem(&self, target: &Object) -> Option<String> {
        SERVICE.tunnel_problem(target)
    }
}
