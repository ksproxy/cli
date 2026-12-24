//! src/kinds/postgres/index.js: PostgreSQL through psql.

use crate::engines::sql::{Dialect, Finding, called_functions, head_words, plain_name, with_first};
use crate::engines::sql_service::{ClientCheck, Invocation, Run, SqlKind, SqlService, read_only, shown, text};
use ksp_base::command::{Client, Output, run_client};
use ksp_base::traits::{Boxed, Detail, Names, Tool};
use ksp_base::{Env, Object, js, paths, shared};
use serde_json::{Value, json};
use std::time::Duration;

const OBJECT_VERBS: [&str; 3] = ["create", "alter", "drop"];
/// Objects that run code, hold rights, reach outside the database or change the server.
const SERVER_OBJECTS: [&str; 22] = [
    "extension",
    "language",
    "function",
    "procedure",
    "routine",
    "aggregate",
    "role",
    "user",
    "group",
    "database",
    "tablespace",
    "server",
    "subscription",
    "publication",
    "event",
    "foreign",
    "operator",
    "cast",
    "conversion",
    "transform",
    "access",
    "system",
];
/// KILL of CrateDB, CANCEL, BACKUP and SNAPSHOT of QuestDB, and ADD, REMOVE, ASSUME and EXIT of QuestDB Enterprise act
/// on the server too.
const SERVER_COMMANDS: [&str; 15] = [
    "do",
    "load",
    "listen",
    "notify",
    "unlisten",
    "checkpoint",
    "import",
    "kill",
    "cancel",
    "backup",
    "snapshot",
    "add",
    "remove",
    "assume",
    "exit",
];
const SETTING_WORDS: [&str; 8] = [
    "role",
    "authorization",
    "session_authorization",
    "default_transaction_read_only",
    "transaction_read_only",
    "characteristics",
    "transaction",
    "global",
];
const TRANSACTION_WORDS: [&str; 16] = [
    "begin",
    "start",
    "commit",
    "end",
    "rollback",
    "abort",
    "savepoint",
    "release",
    "prepare",
    "execute",
    "deallocate",
    "declare",
    "fetch",
    "move",
    "close",
    "lock",
];
/// Names on the lists that are columns too: cron.job.schedule, pg_catalog.pg_file_settings. A name of the lists after a
/// dot counts as a call otherwise.
const COLUMN_NAMES: [&str; 2] = ["schedule", "pg_file_settings"];
/// Functions that read or write server files, run SQL given as text, reach other servers, or act on the server.
const SERVER_FUNCTIONS: [&str; 33] = [
    "pg_stat_file",
    "lo_import",
    "lo_export",
    "lo_unlink",
    "pg_terminate_backend",
    "pg_cancel_backend",
    "pg_reload_conf",
    "pg_rotate_logfile",
    "pg_execute_server_program",
    "pg_logdir_ls",
    "pg_promote",
    "pg_switch_wal",
    "pg_create_restore_point",
    "pg_backup_start",
    "pg_backup_stop",
    "pg_start_backup",
    "pg_stop_backup",
    "pg_log_backend_memory_contexts",
    "set_config",
    "query_to_xml",
    "query_to_xmlschema",
    "query_to_xml_and_xmlschema",
    "cursor_to_xml",
    "cursor_to_xmlschema",
    "ts_stat",
    "ts_rewrite",
    "pg_notify",
    "connectby",
    "xpath_table",
    "schedule",
    "schedule_in_database",
    "unschedule",
    "alter_job",
];
const FUNCTION_PREFIXES: [&str; 7] = [
    "pg_read_",
    "pg_ls_",
    "pg_file_",
    "dblink",
    "pg_background_",
    "crosstab",
    "cron.",
];
/// Functions that wait, or take a lock that outlives the statement.
const WAIT_FUNCTIONS: [&str; 3] = ["pg_sleep", "pg_sleep_for", "pg_sleep_until"];
const WAIT_PREFIXES: [&str; 2] = ["pg_advisory_", "pg_try_advisory_"];

/// The refusal of PgBouncer when it does not take the startup options.
const PGBOUNCER: &str = "unsupported startup parameter";
const PSQL_17: &str =
    "use psql 17 or later: an older psql reads a select through a cursor, which this server refuses or reads whole";
const VERSION_TIME: Duration = Duration::from_secs(5);
const VERSION_MAX_BYTES: usize = 4096;

fn get(words: &[String], at: usize) -> Option<&str> {
    words.get(at).map(String::as_str)
}

/// For each word, whether it is inside a pair of brackets that is closed.
fn bracketed(words: &[String]) -> Vec<bool> {
    // The pairs do not cross, so a count of the pairs that open and close at each place says it in one pass.
    let mut change = vec![0_i64; words.len() + 1];
    let mut open = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if word == "(" {
            open.push(i);
        }
        if word == ")"
            && let Some(from) = open.pop()
        {
            if let Some(at) = change.get_mut(from + 1) {
                *at += 1;
            }
            if let Some(at) = change.get_mut(i) {
                *at -= 1;
            }
        }
    }
    let mut depth = 0;
    change
        .into_iter()
        .take(words.len())
        .map(|step| {
            depth += step;
            depth > 0
        })
        .collect()
}

/// Whether the word at `i` is stdin or stdout as a stream: the statement ends after it, or an option word or "(" follows.
fn stream(words: &[String], i: usize) -> bool {
    let option = |word: &str| word.starts_with(|c: char| c.is_ascii_lowercase() || c == '_');
    matches!(get(words, i), Some("stdin" | "stdout"))
        && get(words, i + 1).is_none_or(|after| after == "(" || option(after))
}

/// Where COPY names a program, a file, or a job: COPY, and those words.
fn copied_files(words: &[String]) -> Vec<Vec<usize>> {
    let quoted = |i: usize| get(words, i).is_some_and(|w| w.starts_with('\''));
    let mut at: Vec<Vec<usize>> = Vec::new();
    if quoted(1) {
        at.push(vec![0, 1]);
    }
    let inside = bracketed(words);
    for (i, (word, inside)) in words.iter().zip(inside).enumerate() {
        if word == "program" || (word == "cancel" && !inside) {
            at.push(vec![0, i]);
        } else if (word == "from" || word == "to") && (quoted(i + 1) || (!inside && !stream(words, i + 1))) {
            at.push(vec![0, i, i + 1]);
        }
    }
    at
}

pub(crate) fn finding(at: &[usize], reason: String, short: &str) -> Finding {
    Finding {
        at: at.iter().map(|&i| i64::try_from(i).unwrap_or(i64::MAX)).collect(),
        reason,
        short: short.to_owned(),
        local_file: false,
    }
}

/// What the fixed lists find in the words, in their order.
pub fn postgres_findings(words: &[String]) -> Vec<Finding> {
    let first = get(words, 0).unwrap_or_default();
    let mut found = Vec::new();
    if first == "copy" {
        let copy = "COPY with a file or a program reads or writes files, or runs a program, on the database server";
        for at in copied_files(words) {
            found.push(finding(&at, copy.to_owned(), "copy with a file or program"));
        }
    }
    if SERVER_COMMANDS.contains(&first) {
        let reason = format!("\"{first}\" runs code or acts on the server outside one query");
        found.push(finding(&[0], reason, "server command"));
    }
    if OBJECT_VERBS.contains(&first) {
        let mut at: Vec<Vec<usize>> = with_first(&head_words(words), |word| SERVER_OBJECTS.contains(&word))
            .into_iter()
            .map(Vec::from)
            .collect();
        if get(words, 1) == Some("service") && get(words, 2) == Some("account") {
            at.push(vec![0, 1, 2]);
        }
        for at in at {
            let reason =
                format!("\"{first}\" of this object can run code, change rights or reach outside the database");
            found.push(finding(&at, reason, "server object"));
        }
    }
    if first == "set" || first == "reset" {
        for at in with_first(words, |word| SETTING_WORDS.contains(&plain_name(word).as_str())) {
            let reason = "changing the role, the transaction or the read-only setting is not allowed: no rule of this target names it";
            found.push(finding(&at, reason.to_owned(), "role or read-only setting"));
        }
    }
    if TRANSACTION_WORDS.contains(&first) {
        let reason = format!("\"{first}\" controls the transaction or a cursor; each statement runs on its own");
        found.push(finding(&[0], reason, "transaction control"));
    }
    for (name, at) in called_functions(words, &SERVER_FUNCTIONS, &FUNCTION_PREFIXES, Some(&COLUMN_NAMES)) {
        let reason =
            format!("the function {name} reads or writes server files, runs SQL given as text, or acts on the server");
        found.push(finding(&at, reason, "server function"));
    }
    for (name, at) in called_functions(words, &WAIT_FUNCTIONS, &WAIT_PREFIXES, Some(&COLUMN_NAMES)) {
        let reason = format!("the function {name} waits or takes a lock on the server");
        found.push(finding(&at, reason, "waiting function"));
    }
    found
}

fn word_character(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The server that the answer to `select version()` names.
pub fn postgres_server(value: &str) -> Option<&'static str> {
    if value
        .strip_prefix("CrateDB")
        .is_some_and(|rest| !word_character(rest.chars().next()))
    {
        return Some("cratedb");
    }
    if value
        .strip_suffix("QuestDB")
        .is_some_and(|rest| !word_character(rest.chars().next_back()))
    {
        return Some("questdb");
    }
    let version = value.strip_prefix("PostgreSQL ")?;
    version.starts_with(|c: char| c.is_ascii_digit()).then_some("postgres")
}

/// psql with fixed options, the statement as the one argument after the last --command, the password in the environment.
/// The settings ride on the startup options and are set again inside the one transaction, because a connection pooler may
/// drop the startup options without an error.
pub fn psql_invocation(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
    let read_only = read_only(target);
    let limit = run.timeout_ms.unwrap_or_default();
    let server_limit = 1.max(limit / 2).max(limit.saturating_sub(1000));
    let mut options = Vec::new();
    let mut settings = Vec::new();
    if read_only {
        options.push("-c default_transaction_read_only=on".to_owned());
        settings.push("SET TRANSACTION READ ONLY".to_owned());
    }
    if text(target, "server") == Some("questdb") {
        options.push(format!("-c statement_timeout={server_limit}"));
    }
    options.push("-c standard_conforming_strings=on".to_owned());
    settings.push(format!("SET LOCAL statement_timeout = {server_limit}"));
    settings.push("SET LOCAL standard_conforming_strings = on".to_owned());

    let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let mut fixed = words(&["--no-psqlrc", "--quiet", "--no-align", "--set", "ON_ERROR_STOP=1"]);
    if !run.probe {
        fixed.extend(words(&["--set", "FETCH_COUNT=1000"]));
    }
    fixed.extend(words(&["--pset", "footer=off", "--single-transaction", "--host"]));
    fixed.push(shown(target, "host"));
    fixed.push("--port".to_owned());
    fixed.push(
        run.tunnel
            .map_or_else(|| shown(target, "port"), |(_, port)| port.to_string()),
    );
    fixed.push("--dbname".to_owned());
    fixed.push(shown(target, "database"));
    fixed.push("--username".to_owned());
    fixed.push(shown(target, "user"));
    fixed.push("--no-password".to_owned());
    for setting in settings {
        fixed.push("--command".to_owned());
        fixed.push(setting);
    }
    fixed.push("--command".to_owned());

    let mut env = Env::new();
    let mut set = |name: &str, value: String| {
        env.insert(name.to_owned(), value);
    };
    if let Some(password) = run.password {
        set("PGPASSWORD", password.to_owned());
    }
    set("PGCONNECT_TIMEOUT", "10".to_owned());
    set("PGAPPNAME", "ksproxy".to_owned());
    if run.startup_options {
        set("PGOPTIONS", options.join(" "));
    }
    if let Some((host, _)) = run.tunnel {
        set("PGHOSTADDR", host.to_owned());
    }
    // The sslmode of libpq for each value of tls: verify-full checks the CA and the host name.
    let tls = text(target, "tls");
    let mode = match tls {
        Some("verify") => Some("verify-full"),
        Some(mode @ ("require" | "prefer")) => Some(mode),
        _ => None,
    };
    if let Some(mode) = mode {
        set("PGSSLMODE", mode.to_owned());
    }
    if tls == Some("verify") {
        let file = target.get("caFile").filter(|v| !v.is_null()).map(js::to_text);
        let file = file.or_else(|| run.ca_bundle.map(str::to_owned));
        set("PGSSLROOTCERT", file.unwrap_or_else(|| "system".to_owned()));
    }
    // Only a target filled from a connection string has these.
    if text(target, "channelBinding") == Some("require") {
        set("PGCHANNELBINDING", "require".to_owned());
    }
    if let Some(methods) = target.get("requireAuth") {
        set("PGREQUIREAUTH", js::to_text(methods));
    }
    Invocation {
        fixed_args: fixed,
        words: vec![statement.to_owned()],
        child_env: env,
        folder_paths: &[],
        ..Invocation::default()
    }
}

/// The major version that `psql --version` says, such as "psql (PostgreSQL) 16.4".
fn major_of(version: &str) -> Option<u64> {
    let rest = version.strip_prefix("psql (PostgreSQL) ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    // A number too long for u64 is above 17 all the same.
    (!digits.is_empty()).then(|| digits.parse().unwrap_or(u64::MAX))
}

/// The advice of the doctor check on CrateDB and QuestDB.
async fn psql_advice(check: ClientCheck<'_>) -> Option<&'static str> {
    if !matches!(text(check.target, "server"), Some("cratedb" | "questdb")) {
        return None;
    }
    let version = run_client(Client {
        program: check.program,
        fixed_args: &[],
        words: &["--version".to_owned()],
        env: check.env,
        child_env: &Env::new(),
        folder_paths: &[],
        home_in_work_folder: false,
        timeout: VERSION_TIME,
        max_bytes: VERSION_MAX_BYTES,
        stop: Some(check.stop),
        kill_at_limit: false,
        files: &[],
        input: None,
    })
    .await
    .ok()?;
    let major = (version.exit_code == Some(0))
        .then(|| major_of(&version.stdout))
        .flatten()?;
    (major < 17).then_some(PSQL_17)
}

const NAMES: Names = Names {
    key: "postgres",
    flag: Some("pg"),
    label: "pg",
    word: "postgres",
    noun: "postgres target",
    count_noun: "postgres target(s)",
};

const TOOL: Tool = Tool {
    name: "postgres_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

pub struct Postgres;

/// The kind `postgres`.
pub fn kind() -> SqlService<Postgres> {
    SqlService(Postgres)
}

impl SqlKind for Postgres {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn title(&self) -> &'static str {
        "PostgreSQL"
    }

    fn tool_bullet(&self) -> &'static str {
        "- `postgres_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a PostgreSQL target."
    }

    fn dialect(&self) -> Dialect {
        Dialect::Postgres
    }

    fn default_port(&self) -> u16 {
        5432
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "shop-db",
            "host": "db.internal",
            "port": 5432,
            "database": "shop",
            "user": "agent_ro",
            "passwordEnv": "SHOP_DB_PASSWORD",
            "description": "shop database, read-only",
            "allow": ["select \\* from orders where id = *", "select count(\\*) from orders"],
        });
        match sample {
            Value::Object(entry) => vec![entry],
            _ => Vec::new(),
        }
    }

    fn findings(&self, words: &[String]) -> Vec<Finding> {
        postgres_findings(words)
    }

    fn program(&self, _target: &Object, env: &Env) -> String {
        paths::psql_bin(env)
    }

    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        psql_invocation(target, statement, run)
    }

    fn server_of(&self, value: &str) -> Option<&'static str> {
        postgres_server(value)
    }

    fn startup_refused(&self, stderr: &str) -> bool {
        stderr.contains(PGBOUNCER)
    }

    fn not_holding(&self) -> &'static [&'static str] {
        &["cratedb", "questdb"]
    }

    fn doctor_advice<'a>(&'a self, check: ClientCheck<'a>, _result: &'a Output) -> Boxed<'a, Option<String>> {
        Box::pin(async move { psql_advice(check).await.map(str::to_owned) })
    }

    /// psql prints a text value as it is, but the server writes a json, jsonb or array value with a quote and a
    /// backslash escaped.
    fn printed_forms(&self, password: &str) -> Vec<String> {
        shared::json_forms(&[password])
    }

    fn notes(&self) -> Vec<String> {
        vec![
            "- Each statement runs inside one transaction, so a statement that cannot run in a transaction, such as VACUUM or CREATE DATABASE, fails.".to_owned(),
            "- COPY with a file, a directory or a program, DO, LOAD, LISTEN and NOTIFY, KILL, CANCEL, BACKUP and SNAPSHOT, ADD, REMOVE, ASSUME and EXIT, extensions, functions, roles and other server objects, changing the role or the read-only setting, transaction control, functions that read server files or run SQL given as text, pg_sleep and the advisory locks: refused unless a rule of this target writes out the word that does it; a word that `*` or `...` matched, or a part of a regex that is not written out, does not count.".to_owned(),
        ]
    }
}
