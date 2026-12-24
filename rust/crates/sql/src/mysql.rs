//! src/kinds/mysql/index.js: MySQL and MariaDB through their own clients.

use crate::engines::sql::{
    Dialect, Finding, Held, MYSQL_CLIENT_WORDS, called_functions, head_words, held_start, pairs_at, plain_name,
    with_first,
};
use crate::engines::sql_service::{ClientCheck, Failure, Invocation, Run, SqlKind, SqlService, read_only, shown, text};
use crate::postgres::finding;
use ksp_base::checks::{Checked, InventoryError};
use ksp_base::command::{Client, Output, run_client};
use ksp_base::traits::{Boxed, Detail, Names, Tool};
use ksp_base::{Env, Object, js, paths, shared};
use serde_json::{Value, json};
use std::time::Duration;

const TUNNEL_VERIFY: &str = "\"tls\": \"verify\" cannot be used through a tunnel, because the MySQL and MariaDB clients check the certificate's name against the address they connect to, which is 127.0.0.1 there; write \"tls\": \"prefer\" instead and leave out \"caFile\", which only \"verify\" uses";
const MARIADB_WAY: &str =
    "set \"tls\" to \"verify\" (with \"caFile\" when this system does not trust the CA), or to \"prefer\"";
const MARIADB_TUNNEL_WAY: &str = "set \"tls\" to \"prefer\": through a tunnel \"verify\" cannot be used, and the MariaDB client cannot require TLS without a check";
const CLIENTS: [&str; 2] = ["mysql", "mariadb"];
const ROW_LIMIT: u32 = 1000;
const VERSION_TIME: Duration = Duration::from_secs(5);
const VERSION_MAX_BYTES: usize = 4096;
const OBJECT_VERBS: [&str; 4] = ["create", "alter", "drop", "rename"];
/// Objects that run code, hold rights or change the server.
const SERVER_OBJECTS: [&str; 11] = [
    "user",
    "role",
    "function",
    "procedure",
    "event",
    "trigger",
    "server",
    "tablespace",
    "logfile",
    "instance",
    "resource",
];
/// TiDB has its own: BACKUP and RESTORE with external storage, FLASHBACK, ADMIN, CANCEL of a job, TRAFFIC, PLAN
/// REPLAYER, QUERY WATCH and RECOMMEND INDEX.
const SERVER_COMMANDS: [&str; 26] = [
    "handler",
    "install",
    "uninstall",
    "shutdown",
    "restart",
    "reset",
    "purge",
    "change",
    "start",
    "stop",
    "kill",
    "flush",
    "grant",
    "revoke",
    "clone",
    "binlog",
    "import",
    "backup",
    "restore",
    "flashback",
    "admin",
    "cancel",
    "traffic",
    "plan",
    "query",
    "recommend",
];
const TRANSACTION_WORDS: [&str; 11] = [
    "begin",
    "commit",
    "rollback",
    "savepoint",
    "release",
    "lock",
    "unlock",
    "prepare",
    "execute",
    "deallocate",
    "xa",
];
/// CONFIG and BINDING of TiDB change the cluster; ROLE changes the roles of the account. The time limit of the server
/// too, so that the agent cannot lift it for its statement.
const SETTING_WORDS: [&str; 12] = [
    "global",
    "persist",
    "persist_only",
    "password",
    "transaction",
    "transaction_read_only",
    "tx_read_only",
    "config",
    "binding",
    "role",
    "max_execution_time",
    "max_statement_time",
];
const SERVER_FUNCTIONS: [&str; 5] = ["load_file", "sys_exec", "sys_eval", "sys_get", "sys_set"];
/// Functions that wait, repeat work or take a lock; the server may go on with them after the client is stopped.
const WAIT_FUNCTIONS: [&str; 11] = [
    "sleep",
    "benchmark",
    "get_lock",
    "release_lock",
    "release_all_locks",
    "is_free_lock",
    "is_used_lock",
    "master_pos_wait",
    "source_pos_wait",
    "wait_for_executed_gtid_set",
    "wait_until_sql_thread_after_gtids",
];
const SETTING: &str = "changing a global setting, a password, the transaction or the read-only setting is not allowed: no rule of this target names it";
const UNSURE_HELD: &str = "SET STATEMENT runs the statement after FOR, and its FOR cannot be found for certain here: no rule of this target writes out every word";
const NOOP: &str = "TiDB takes SET SESSION TRANSACTION READ ONLY only with tidb_enable_noop_functions on, and then writes all the same: use an account that may only read";

fn get(words: &[String], at: usize) -> Option<&str> {
    words.get(at).map(String::as_str)
}

/// LOAD DATA or LOAD XML: LOAD, DATA or XML, and the word LOCAL when it comes before INFILE, where the grammar puts it;
/// `local_file` says that the client reads a file of this machine.
fn load_finding(words: &[String]) -> Option<Finding> {
    if get(words, 0) != Some("load") || !matches!(get(words, 1), Some("data" | "xml")) {
        return None;
    }
    let local = [2, 3].into_iter().find(|&i| get(words, i) == Some("local"));
    let at: Vec<usize> = [0, 1].into_iter().chain(local).collect();
    let reason = "LOAD DATA and LOAD XML read a file on the database server or on this machine";
    Some(Finding {
        local_file: local.is_some(),
        ..finding(&at, reason.to_owned(), "load data")
    })
}

/// SET of a global setting, a password, the transaction, read-only or the time limit: SET and each such word. A word
/// right after one @ names a user variable, which is no setting of the server; after @@ it is one.
fn setting_findings(words: &[String]) -> Vec<Finding> {
    let found = words.iter().enumerate().filter(|(i, word)| {
        let variable = *i >= 1 && get(words, i - 1) == Some("@") && !(*i >= 2 && get(words, i - 2) == Some("@"));
        SETTING_WORDS.contains(&plain_name(word).as_str()) && !variable
    });
    found
        .map(|(i, _)| finding(&[0, i], SETTING.to_owned(), "server setting"))
        .collect()
}

/// What the fixed lists find in the words, in their order. SET STATEMENT ... FOR: the settings before FOR as those of
/// SET, then the findings of the statement after FOR at its indexes in the words; one whose FOR cannot be found for
/// certain is one finding that tests every word.
pub fn mysql_findings(words: &[String]) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut from = 0;
    loop {
        let rest = words.get(from..).unwrap_or_default();
        let (mut here, held) = match held_start(rest) {
            Held::Unsure => {
                let every: Vec<usize> = (0..rest.len()).collect();
                (vec![finding(&every, UNSURE_HELD.to_owned(), "set statement")], None)
            }
            Held::Not => (statement_findings(rest), None),
            Held::At(held) => (setting_findings(rest.get(..held).unwrap_or_default()), Some(held)),
        };
        let offset = i64::try_from(from).unwrap_or(i64::MAX);
        for finding in &mut here {
            finding.at.iter_mut().for_each(|at| *at = at.saturating_add(offset));
        }
        found.append(&mut here);
        match held {
            Some(held) => from += held,
            None => return found,
        }
    }
}

/// The findings of one statement.
fn statement_findings(words: &[String]) -> Vec<Finding> {
    let first = get(words, 0).unwrap_or_default();
    let server_file = "INTO OUTFILE, INTO DUMPFILE and DATA or INDEX DIRECTORY write files on the database server";
    let mut found = Vec::new();
    if MYSQL_CLIENT_WORDS.contains(&first) {
        let reason = format!("\"{first}\" is a command of the mysql client, not SQL");
        found.push(finding(&[0], reason, "client command"));
    }
    found.extend(load_finding(words));
    let files = pairs_at(words, &["into"], &["outfile", "dumpfile"])
        .into_iter()
        .chain(pairs_at(words, &["data", "index"], &["directory"]));
    found.extend(files.map(|at| finding(&at, server_file.to_owned(), "server file")));
    if SERVER_COMMANDS.contains(&first) {
        let reason = format!("\"{first}\" acts on the server, its rights or its replication");
        found.push(finding(&[0], reason, "server command"));
    }
    if TRANSACTION_WORDS.contains(&first) {
        let reason = format!(
            "\"{first}\" controls the transaction or runs a prepared statement; each statement runs on its own"
        );
        found.push(finding(&[0], reason, "transaction control"));
    }
    if first == "set" {
        found.extend(setting_findings(words));
    }
    if OBJECT_VERBS.contains(&first) {
        for at in with_first(&head_words(words), |word| SERVER_OBJECTS.contains(&word)) {
            let reason = format!("\"{first}\" of this object can run code, change rights or change the server");
            found.push(finding(&at, reason, "server object"));
        }
    }
    for (name, at) in called_functions(words, &SERVER_FUNCTIONS, &[], None) {
        let reason = format!("the function {name} reads server files or runs a program");
        found.push(finding(&at, reason, "server function"));
    }
    for (name, at) in called_functions(words, &WAIT_FUNCTIONS, &[], None) {
        let reason = format!(
            "the function {name} waits, repeats work or takes a lock on the server, and the time limit may not stop it there"
        );
        found.push(finding(&at, reason, "waiting function"));
    }
    found
}

/// What a call needs at its run: the client may read a file of this machine only when the rule that allowed the call
/// passed LOAD DATA with the word LOCAL.
pub fn mysql_run_of(passed: &[Finding]) -> Object {
    let mut run = Object::new();
    if passed.iter().any(|finding| finding.local_file) {
        run.insert("localInfile".to_owned(), true.into());
    }
    run
}

/// Both clients check the certificate's name against --host, which is the loopback address through a tunnel, so verify
/// could never pass.
pub fn mysql_tunnel_problem(target: &Object) -> Option<String> {
    (text(target, "tls") == Some("verify")).then(|| TUNNEL_VERIFY.to_owned())
}

/// Which client the program is, for its TLS options: the MariaDB client says MariaDB in its version, whatever its name,
/// and any other is the MySQL client.
async fn client_family(check: ClientCheck<'_>) -> Result<Option<String>, Failure> {
    let prefer = text(check.target, "tls") == Some("prefer");
    let program = check.program;
    let result = run_client(Client {
        program,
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
    .await;
    let Some(result) = result.ok().filter(|result| result.exit_code == Some(0)) else {
        let runs =
            format!("ksproxy reads the version of the client to choose its TLS options; check that {program} runs");
        return Err(Failure {
            error: format!("could not run {program} --version"),
            way_out: if prefer {
                runs
            } else {
                format!("{runs}, or set \"tls\" to \"prefer\"")
            },
        });
    };
    let family = if result.stdout.contains("MariaDB") {
        "mariadb"
    } else {
        "mysql"
    };
    if family == "mariadb" && text(check.target, "tls") == Some("require") {
        return Err(Failure {
            error: "the MariaDB client cannot require TLS without a check".to_owned(),
            way_out: if check.tunnelled {
                MARIADB_TUNNEL_WAY
            } else {
                MARIADB_WAY
            }
            .to_owned(),
        });
    }
    Ok(Some(family.to_owned()))
}

/// The TLS options of a call. For prefer the MySQL client gets none. The MariaDB client gets TLS without a check, which
/// goes on in plain text when the server offers no TLS. Both read the CA file from --ssl-ca: the caFile of the target,
/// else the bundle of the extra CAs, else none.
fn tls_args(target: &Object, ca_bundle: Option<&str>) -> Vec<String> {
    let mariadb = text(target, "family") == Some("mariadb");
    let owned = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let tls = text(target, "tls");
    if tls == Some("prefer") {
        return if mariadb {
            owned(&["--ssl", "--skip-ssl-verify-server-cert"])
        } else {
            Vec::new()
        };
    }
    let file = target.get("caFile").filter(|v| !v.is_null()).map(js::to_text);
    let file = file.or_else(|| ca_bundle.map(str::to_owned));
    let mut args = if mariadb {
        owned(&["--ssl", "--ssl-verify-server-cert"])
    } else {
        let mode = if tls == Some("verify") {
            "VERIFY_IDENTITY"
        } else {
            "REQUIRED"
        };
        vec![format!("--ssl-mode={mode}")]
    };
    args.extend(file.map(|file| format!("--ssl-ca={file}")));
    args
}

/// Whether the version in a match, a part that is not there 0, is the least one or later.
fn at_least(version: [f64; 3], least: [f64; 3]) -> bool {
    for (part, least) in version.into_iter().zip(least) {
        if part != least {
            return part > least;
        }
    }
    true
}

/// The digits at the start of the text as a number, and what follows them.
fn number(text: &str) -> Option<(f64, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (digits, rest) = text.split_at_checked(end)?;
    Some((digits.parse().ok()?, rest))
}

/// `(\d+)\.(\d+)\.\d+` at the start of the text: the first two numbers, the third and what follows.
fn version(text: &str) -> Option<([f64; 3], &str)> {
    let (major, rest) = number(text)?;
    let (minor, rest) = number(rest.strip_prefix('.')?)?;
    let (patch, rest) = number(rest.strip_prefix('.')?)?;
    Some(([major, minor, patch], rest))
}

/// The server that the answer to `select version()` names, which starts with a version number. MySQL before 5.7.8 and
/// MariaDB before 10.1 name none: they do not know the time limit of the server.
pub fn mysql_server(value: &str) -> Option<&'static str> {
    let lower = value.to_ascii_lowercase();
    if lower.contains("-mariadb") {
        // The first place where a version stands right before "-mariadb".
        let found = lower.char_indices().find_map(|(at, _)| {
            let (parts, rest) = version(lower.get(at..)?)?;
            rest.starts_with("-mariadb").then_some(parts)
        })?;
        let [major, minor, _] = found;
        return at_least([major, minor, 0.0], [10.0, 1.0, 0.0]).then_some("mariadb");
    }
    let (parts, suffix) = version(&lower)?;
    if suffix.starts_with("-tidb-") {
        return Some("tidb");
    }
    if suffix.starts_with("-vitess") {
        return Some("vitess");
    }
    // Only build marks may follow: -log, -28, -0ubuntu0.22.04.1.
    let mark = |mark: &str| {
        let numbered = mark.starts_with(|c: char| c.is_ascii_digit())
            && mark.chars().all(|c| c.is_ascii_alphanumeric() || "_.~+".contains(c));
        numbered || ["log", "debug", "valgrind", "commercial", "enterprise"].contains(&mark)
    };
    let marks = suffix.is_empty() || suffix.strip_prefix('-').is_some_and(|s| s.split('-').all(mark));
    (marks && at_least(parts, [5.0, 7.0, 8.0])).then_some("mysql")
}

/// The time limit of the server, a session setting, by the server that the question at open named. A server that is not
/// known gets none, as each refuses the other's name. The setting keeps a smaller limit that the owner set.
fn server_limit(server: Option<&str>, timeout_ms: Option<u64>) -> Option<String> {
    let least = |name: &str, value: &str| format!("IF(@@{name}=0,{value},LEAST(@@{name},{value}))");
    let timeout_ms = timeout_ms?;
    match server? {
        "mariadb" => {
            // Milliseconds as seconds, as JavaScript writes the quotient.
            #[allow(clippy::cast_precision_loss)]
            let seconds = js::number_text(timeout_ms as f64 / 1000.0);
            Some(format!(
                "SET SESSION max_statement_time={}",
                least("max_statement_time", &seconds)
            ))
        }
        "mysql" | "tidb" => {
            let limit = least("max_execution_time", &timeout_ms.to_string());
            Some(format!("SET SESSION max_execution_time=CAST({limit} AS UNSIGNED)"))
        }
        _ => None,
    }
}

/// The client with fixed options, the statement glued to --execute= as one argument, the password in the environment.
/// utf8mb4 keeps the client from reading a backtick as part of a multi-byte character; the login file named inside the
/// empty working folder does not exist. The client reads no file of this machine for LOAD DATA LOCAL but in the run of a
/// call whose decision said so. The statement is never changed or wrapped.
pub fn mysql_invocation(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
    let mut init = vec![format!("SET SESSION sql_select_limit={ROW_LIMIT}")];
    init.extend(server_limit(text(target, "server"), run.timeout_ms));
    if read_only(target) {
        init.push("SET SESSION TRANSACTION READ ONLY".to_owned());
    }
    let local = run.decided.get("localInfile") == Some(&Value::Bool(true));
    let mut fixed: Vec<String> = ["--no-defaults", "--batch", "--quick", "--default-character-set=utf8mb4"]
        .iter()
        .map(|w| (*w).to_owned())
        .collect();
    fixed.push(format!("--local-infile={}", u8::from(local)));
    fixed.push("--connect-timeout=10".to_owned());
    match run.tunnel {
        None => {
            fixed.push(format!("--host={}", shown(target, "host")));
            fixed.push(format!("--port={}", shown(target, "port")));
        }
        Some((host, port)) => {
            fixed.push(format!("--host={host}"));
            fixed.push(format!("--port={port}"));
            fixed.push("--protocol=TCP".to_owned());
        }
    }
    fixed.push(format!("--database={}", shown(target, "database")));
    fixed.push(format!("--user={}", shown(target, "user")));
    fixed.extend(tls_args(target, run.ca_bundle));
    fixed.push(format!("--init-command={}", init.join("; ")));
    let mut env = Env::new();
    if let Some(password) = run.password {
        env.insert("MYSQL_PWD".to_owned(), password.to_owned());
    }
    Invocation {
        fixed_args: fixed,
        words: vec![format!("--execute={statement}")],
        child_env: env,
        folder_paths: &[("MYSQL_TEST_LOGIN_FILE", "no-login-file.cnf")],
        ..Invocation::default()
    }
}

/// A value as the client prints it in batch mode, where that is not the value itself: a backslash, a tab, a newline and a
/// NUL are written as a backslash and a letter. The value is taken as it is, and as JSON writes it.
pub fn batch_forms(value: &str) -> Vec<String> {
    let mut forms: Vec<String> = Vec::new();
    let written = std::iter::once(value.to_owned()).chain(shared::json_forms(&[value]));
    for text in written {
        let mut printed = String::new();
        for c in text.chars() {
            match c {
                '\\' => printed.push_str("\\\\"),
                '\t' => printed.push_str("\\t"),
                '\n' => printed.push_str("\\n"),
                '\0' => printed.push_str("\\0"),
                c => printed.push(c),
            }
        }
        if printed != value && !forms.contains(&printed) {
            forms.push(printed);
        }
    }
    forms
}

const NAMES: Names = Names {
    key: "mysql",
    flag: Some("mysql"),
    label: "my",
    word: "mysql",
    noun: "mysql target",
    count_noun: "mysql target(s)",
};

const TOOL: Tool = Tool {
    name: "mysql_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

pub struct Mysql;

/// The kind `mysql`.
pub fn kind() -> SqlService<Mysql> {
    SqlService(Mysql)
}

impl SqlKind for Mysql {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn title(&self) -> &'static str {
        "MySQL"
    }

    fn tool_bullet(&self) -> &'static str {
        "- `mysql_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a MySQL target."
    }

    fn dialect(&self) -> Dialect {
        Dialect::Mysql
    }

    fn default_port(&self) -> u16 {
        3306
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "crm-db",
            "host": "crm-db.internal",
            "port": 3306,
            "database": "crm",
            "user": "agent_ro",
            "passwordEnv": "CRM_DB_PASSWORD",
            "client": "mysql",
            "description": "crm database, read-only",
            "allow": ["show tables", "describe customers", "select \\* from customers where id = *"],
        });
        match sample {
            Value::Object(entry) => vec![entry],
            _ => Vec::new(),
        }
    }

    fn extra_keys(&self) -> &'static [&'static str] {
        &["client"]
    }

    fn extra(&self, entry: &Object, place: &str) -> Checked<Object> {
        let client = match entry.get("client") {
            None => "mysql",
            Some(client) => match client.as_str().filter(|client| CLIENTS.contains(client)) {
                Some(client) => client,
                None => {
                    return Err(InventoryError(format!(
                        "{place}: client: must be \"mysql\" or \"mariadb\""
                    )));
                }
            },
        };
        let mut extra = Object::new();
        extra.insert("client".to_owned(), client.into());
        Ok(extra)
    }

    fn findings(&self, words: &[String]) -> Vec<Finding> {
        mysql_findings(words)
    }

    fn run_of(&self, passed: &[Finding]) -> Object {
        mysql_run_of(passed)
    }

    fn program(&self, target: &Object, env: &Env) -> String {
        paths::mysql_bin(env, &shown(target, "client"))
    }

    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        mysql_invocation(target, statement, run)
    }

    fn server_of(&self, value: &str) -> Option<&'static str> {
        mysql_server(value)
    }

    fn not_holding(&self) -> &'static [&'static str] {
        &["tidb", "vitess"]
    }

    fn client_family<'a>(&'a self, check: ClientCheck<'a>) -> Boxed<'a, Result<Option<String>, Failure>> {
        Box::pin(client_family(check))
    }

    /// The advice of the doctor check when TiDB refused SET SESSION TRANSACTION READ ONLY.
    fn doctor_advice<'a>(&'a self, check: ClientCheck<'a>, result: &'a Output) -> Boxed<'a, Option<String>> {
        let refused = read_only(check.target)
            && result.exit_code != Some(0)
            && result.stderr.to_ascii_lowercase().contains("noop implementation");
        Box::pin(async move { refused.then(|| NOOP.to_owned()) })
    }

    fn printed_forms(&self, password: &str) -> Vec<String> {
        batch_forms(password)
    }

    fn notes(&self) -> Vec<String> {
        vec![
            "- Double quotes make a string here; quote a name with backticks. A backslash is refused inside a string too, and `#` starts a comment.".to_owned(),
            format!("- At most {ROW_LIMIT} rows per result. LOAD DATA, INTO OUTFILE and INTO DUMPFILE, commands of the mysql client, server commands, global settings, users and other server objects, transaction control, LOAD_FILE, and SLEEP, BENCHMARK and the lock and wait functions: refused unless a rule of this target writes out the word that does it; a word that `*` or `...` matched, or a part of a regex that is not written out, does not count. The time limit stops the client, and on most servers it also stops a SELECT at the server (on MariaDB every statement); another statement may go on at the server until it ends."),
        ]
    }

    fn tunnel_problem(&self, target: &Object) -> Option<String> {
        mysql_tunnel_problem(target)
    }
}
