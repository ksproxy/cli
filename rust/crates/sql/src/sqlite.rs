//! src/kinds/sqlite/index.js: a SQLite database file, on this machine or on the last server of a route, read by the
//! sqlite3 client with fixed arguments. The agent's statement goes to sqlite3 on standard input only, exactly as
//! written; no command line ever holds a word of it. There is no credential.

use crate::engines::sql::{
    Dialect, Finding, called_function, called_functions, plain_name, read_statement, sql_rule_warnings,
    statement_not_text, word_starts,
};
use crate::engines::sql_service::{
    block_rule_warnings, blocked_line, blocked_statement, check_read_only, check_sql_allow, check_sql_block,
    decide_statement, places, read_only, shown, statement_field_warnings, text, thrown, writes_data,
};
use crate::postgres::finding;
use ksp_base::allowlist::{self, Allow, Decision};
use ksp_base::checks::{Checked, InventoryError, check_keys, check_review};
use ksp_base::command::{Client, Output, resolve_program, run_client};
use ksp_base::doctor::{self, DOCTOR_MAX_BYTES};
use ksp_base::local_folder::{Problem, is_inside, protected_paths, realish, session_protected};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed, Opened,
    Performed, RecordCtx, Tool, Tunnel, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths, shared, spans};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

const NOUN: &str = "sqlite target";
const DIALECT: Dialect = Dialect::Sqlite;
const KEYS: [&str; 7] = ["name", "file", "readOnly", "description", "allow", "block", "review"];
pub const FIXED_ARGS: [&str; 5] = ["-init", "/dev/null", "-safe", "-bail", "-batch"];
/// -init /dev/null comes first here too: sqlite3 reads ~/.sqliterc before it prints its version.
const VERSION_ARGS: [&str; 3] = ["-init", "/dev/null", "--version"];
/// The name of the client on a server, the first word of every run there.
const REMOTE_PROGRAM: &str = "sqlite3";
const VERSION_TIME: Duration = Duration::from_secs(5);
const VERSION_MAX_BYTES: usize = 4096;
const PROBE_TIME: Duration = Duration::from_secs(10);
const CHECK: &str = "select 1";
/// The exit code of a shell that did not find the program.
const NOT_FOUND: i32 = 127;
/// A command of the sqlite3 client is one line; a statement with one and a second line is refused for every rule.
pub const DOT_COMMAND_LINE: &str = "a line that starts with \".\" is a command of the sqlite3 client, which is one line: a statement that holds one may hold no other line";
const DOT_REASON: &str = "a line that starts with \".\" is a command of the sqlite3 client, not SQL";
const PRAGMA_REASON: &str = "a PRAGMA with a value, after \"=\" or in brackets, can change the database or how sqlite3 reads it; PRAGMA NAME alone is left to the rules";
/// Functions of sqlite3 without a table form that read or write files, run a program or load code, refused when called.
pub const FILE_FUNCTIONS: [&str; 7] = [
    "load_extension",
    "readfile",
    "writefile",
    "edit",
    "fts3_tokenizer",
    "zipfile_cds",
    "realpath",
];
/// Names refused wherever they stand, in any quotes and any letter case, each with its short text.
pub const ANYWHERE: [(&str, &str); 10] = [
    ("fsdir", "file function"),
    ("zipfile", "file function"),
    ("sqlite_dbpage", "file function"),
    ("sqlite_dbdata", "file function"),
    ("sqlite_dbptr", "file function"),
    ("bytecode", "query function"),
    ("tables_used", "query function"),
    ("sha3_query", "query function"),
    ("sha1_query", "query function"),
    ("pragma_optimize", "pragma"),
];
/// Functions that write inside the database from a select.
const WRITE_FUNCTIONS: [&str; 1] = ["optimize"];
pub const OWN_FILES: &str = "ksproxy's own files are off limits";
pub const NOT_ON_SERVER: &str = "sqlite3 was not found on the server";
pub const READ_WRITE_TUNNEL: &str = "\"readOnly\": false cannot be used through a tunnel: a statement cut short on its way to the server would still run, so a file on a server is read-only";
const CUT_HINT: &str = "fewer columns, a WHERE and a LIMIT, or count(*) first";

/// The file of an entry: an absolute path of letters, digits and _ . / -, without a ".." part.
pub fn check_file(value: Option<&Value>, place: &str) -> Checked<String> {
    let file = value
        .and_then(Value::as_str)
        .filter(|file| file.starts_with('/') && file.chars().all(|c| c.is_ascii_alphanumeric() || "_./-".contains(c)));
    let Some(file) = file else {
        return Err(InventoryError(format!(
            "{place}: file: must be an absolute path of letters, digits, \"_\", \".\", \"/\" and \"-\""
        )));
    };
    if file.split('/').any(|part| part == "..") {
        return Err(InventoryError(format!("{place}: file: must not have a \"..\" part")));
    }
    Ok(file.to_owned())
}

/// The arguments of sqlite3 after its name: the fixed words, -readonly unless the target says "readOnly": false, then
/// the file. `run` is what the decision of the call said its run needs: with withoutSafe the fixed words leave out -safe.
pub fn sqlite_args(target: &Object, run: &Object) -> Vec<String> {
    let without_safe = run.get("withoutSafe") == Some(&Value::Bool(true));
    let mut args: Vec<String> = FIXED_ARGS
        .iter()
        .filter(|arg| !(without_safe && **arg == "-safe"))
        .map(|arg| (*arg).to_owned())
        .collect();
    if read_only(target) {
        args.push("-readonly".to_owned());
    }
    args.push(shown(target, "file"));
    args
}

/// The words of a run on a server: sqlite3, then its arguments. Each comes from the kind or the inventory.
pub fn remote_words(target: &Object, run: &Object) -> Vec<String> {
    let mut words = vec![REMOTE_PROGRAM.to_owned()];
    words.extend(sqlite_args(target, run));
    words
}

/// The name a word gives, in lower case, without its quotes of any kind: also single quotes, since sqlite takes a string
/// where only a name can stand.
fn name_in(word: &str) -> String {
    match word.strip_prefix('\'') {
        Some(rest) => {
            let mut chars = rest.chars();
            chars.next_back();
            js::lower(&chars.as_str().replace("''", "'"))
        }
        None => plain_name(word),
    }
}

/// The places in the text, in UTF-16 units, of each "." that starts a line, after blanks.
fn dots(text: &str) -> Vec<usize> {
    let mut at = 0;
    let mut starts = true;
    let mut found = Vec::new();
    for c in text.chars() {
        match c {
            '\r' | '\n' => starts = true,
            ' ' | '\t' => {}
            '.' => {
                if starts {
                    found.push(at);
                }
                starts = false;
            }
            _ => starts = false,
        }
        at += c.len_utf16();
    }
    found
}

/// The indexes of each line that starts with ".": the "." and the word after it. A "." that is no word of its own, inside
/// a quoted text, gets -1, which no rule names.
fn dot_lines(text: &str, words: &[String]) -> Vec<Vec<i64>> {
    let found = dots(text);
    if found.is_empty() {
        return Vec::new();
    }
    let starts = word_starts(text, DIALECT).unwrap_or_default();
    found
        .into_iter()
        .map(|dot| match starts.iter().position(|&start| start == dot) {
            Some(at) if at < words.len() => {
                let at = i64::try_from(at).unwrap_or(i64::MAX - 1);
                vec![at, at + 1]
            }
            _ => vec![-1],
        })
        .collect()
}

/// What the fixed lists find, in their order. `text` is the statement as written, `words` what the reader made of it.
pub fn sqlite_findings(text: &str, words: &[String]) -> Vec<Finding> {
    let mut found: Vec<Finding> = dot_lines(text, words)
        .into_iter()
        .map(|at| Finding {
            at,
            reason: DOT_REASON.to_owned(),
            short: "dot command".to_owned(),
            local_file: false,
        })
        .collect();
    let each = |word: &'static str| words.iter().enumerate().filter(move |(_, w)| *w == word);
    for (i, word) in words
        .iter()
        .enumerate()
        .filter(|(_, w)| *w == "attach" || *w == "detach")
    {
        let reason = format!("\"{word}\" opens or closes another database file");
        found.push(finding(&[i], reason, "attach"));
    }
    for (i, _) in each("vacuum") {
        let reason = "\"vacuum\" rewrites the database file, and VACUUM INTO writes a new file";
        found.push(finding(&[i], reason.to_owned(), "vacuum"));
    }
    // Each "=" or "(" after the first word pragma: a PRAGMA with a value.
    if let Some(at) = words.iter().position(|w| w == "pragma") {
        let values = words
            .iter()
            .enumerate()
            .skip(at + 1)
            .filter(|(_, w)| *w == "=" || *w == "(");
        for (i, _) in values {
            found.push(finding(&[at, i], PRAGMA_REASON.to_owned(), "pragma"));
        }
    }
    for (name, at) in called_functions(words, &FILE_FUNCTIONS, &[], None) {
        let reason =
            format!("the function {name} reads or writes files, or loads code, on the machine where sqlite3 runs");
        found.push(finding(&at, reason, "file function"));
    }
    for (i, word) in words.iter().enumerate() {
        let name = name_in(word);
        let Some((_, short)) = ANYWHERE.iter().find(|(listed, _)| *listed == name) else {
            continue;
        };
        let reason = match *short {
            "file function" => format!("{name} reads or writes files, or the raw pages of the database file"),
            "query function" => {
                format!("{name} runs or prepares SQL given as text, which these checks and the rules never see")
            }
            _ => format!("{name} runs a PRAGMA that can write to the database"),
        };
        found.push(finding(&[i], reason, short));
    }
    found
}

/// The form rule of a dot command, which no rule opens: a text with a line that starts with "." holds no line break.
fn dot_command_line(text: &str) -> bool {
    !dots(text).is_empty() && text.contains(['\r', '\n'])
}

/// The paths that a file on this machine may not reach: ksproxy's own folders, and the list `protected`, as written and
/// by real path.
pub fn guard_of(protected: &[String], env: &Env) -> Result<Vec<String>, String> {
    let mut target = Object::new();
    target.insert("protected".to_owned(), json!(protected));
    protected_paths(&target, env, paths::PLATFORM)
}

/// Why a file on this machine may not be read, or None: a link that cannot be resolved, or a file that is, lies inside or
/// holds one of the guarded paths, as written or by its real path. open checks it, and decide, perform and probe again,
/// so a file swapped for a link after open is refused.
pub fn file_problem(file: &str, guarded: &[String]) -> Option<Problem> {
    let problem = |reason: String, short: &str| {
        Some(Problem {
            reason,
            short: short.to_owned(),
        })
    };
    let (Some(real), Ok(resolved)) = (realish(file, paths::PLATFORM), js::path::resolve(&[file])) else {
        return problem(format!("file cannot be resolved: {file}"), "unresolvable file");
    };
    let fold = paths::is_case_insensitive(paths::PLATFORM);
    let touches = |p: &String| is_inside(&resolved, p, fold) || is_inside(&real, p, fold) || is_inside(p, &real, fold);
    guarded.iter().any(touches).then(|| Problem {
        reason: OWN_FILES.to_owned(),
        short: "ksproxy files".to_owned(),
    })
}

/// The guard of a target whose file is on this machine, after open: the protected list of its record, or an empty list;
/// ksproxy's own folders are always in it. When they cannot be worked out, nothing may be read.
fn local_problem(target: &Object, env: &Env) -> Option<Problem> {
    let listed = target.get("protected").and_then(Value::as_array);
    let listed: Vec<String> = listed
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let Some(file) = text(target, "file") else {
        // As the JavaScript says for a path that is no text.
        return Some(Problem {
            reason: format!("file cannot be resolved: {}", shown(target, "file")),
            short: "unresolvable file".to_owned(),
        });
    };
    match guard_of(&listed, env) {
        Ok(guarded) => file_problem(file, &guarded),
        Err(error) => Some(Problem {
            reason: error.clone(),
            short: error,
        }),
    }
}

/// The `protected` list of a record. Without ksproxy's own folders it holds the files alone; the guard adds the folders
/// at each call.
fn protected_of(listed: Result<Vec<String>, String>, files: &[String]) -> Vec<String> {
    listed.unwrap_or_else(|_| files.to_vec())
}

/// The version that `sqlite3 --version` printed first, as text, major and minor.
fn version_of(stdout: &str) -> Option<(&str, u64, u64)> {
    let text = js::trim(stdout);
    let digits = |from: usize| {
        let rest = text.get(from..).unwrap_or_default();
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        (end > 0).then_some(from + end)
    };
    let number = |from: usize, to: usize| {
        let digits = text.get(from..to).unwrap_or_default();
        digits.parse().unwrap_or(u64::MAX)
    };
    let major = digits(0)?;
    if !text.get(major..)?.starts_with('.') {
        return None;
    }
    let minor = digits(major + 1)?;
    let mut end = minor;
    while text.get(end..).is_some_and(|rest| rest.starts_with('.')) {
        match digits(end + 1) {
            Some(next) => end = next,
            None => break,
        }
    }
    let next = text.get(end..)?.chars().next();
    if !next.is_none_or(js::is_space) {
        return None;
    }
    Some((text.get(..end)?, number(0, major), number(major + 1, minor)))
}

/// The first line that a failed run wrote to stderr, cleaned and short, or its exit code when it wrote nothing.
fn failure_text(exit_code: Option<i32>, stderr: &str, what: &str) -> String {
    let first = js::trim(stderr).split('\n').next().unwrap_or_default();
    let line = doctor::shown::<&str>(first, &[]);
    if line.is_empty() {
        let code = exit_code.map_or_else(|| "null".to_owned(), |code| code.to_string());
        format!("{what} exited with code {code}")
    } else {
        line
    }
}

/// Why the version check fails, or None when sqlite3 is 3.37 or later, which brought -safe. `remote`: the run was on a
/// server, where a shell that ends with code 127 and says on its first line that sqlite3 was not found did not find it.
pub fn version_problem(result: &Output, remote: bool, stopped: bool) -> Option<String> {
    if result.timed_out {
        return Some(format!("the version check of sqlite3 {}", doctor::stopped(stopped)));
    }
    let first = result.stderr.split('\n').next().unwrap_or_default();
    let not_found = first.contains(REMOTE_PROGRAM) && first.contains("not found");
    if remote && result.exit_code == Some(NOT_FOUND) && not_found {
        return Some(NOT_ON_SERVER.to_owned());
    }
    if result.exit_code != Some(0) {
        return Some(failure_text(result.exit_code, &result.stderr, "sqlite3 --version"));
    }
    let found = version_of(&result.stdout);
    if found.is_some_and(|(_, major, minor)| major > 3 || (major == 3 && minor >= 37)) {
        return None;
    }
    let found = found.map_or("no version", |(text, _, _)| text);
    Some(format!("sqlite3 3.37 or later is needed for -safe (found {found})"))
}

fn output_of(done: Performed) -> Output {
    Output {
        exit_code: done.exit_code,
        stdout: done.stdout,
        stderr: done.stderr,
        timed_out: done.timed_out,
        truncated: done.truncated,
        cut_off: done.cut_off,
    }
}

/// What one run of sqlite3 is made with.
struct Run<'a> {
    env: &'a Env,
    time_limit: Duration,
    max_bytes: usize,
    stop: watch::Receiver<bool>,
    /// As `Client::kill_at_limit`: a call and the doctor check, not open and not the probe.
    kill_at_limit: bool,
}

/// A run of words on the server: a run that the time limit or the signal stopped gets an empty stderr, which is then the
/// fixed text of a failed route.
async fn on_server(tunnel: &Arc<dyn Tunnel>, words: &[String], input: &str, run: Run<'_>) -> Result<Output, String> {
    let done = tunnel
        .run(
            words,
            input.as_bytes(),
            run.time_limit,
            run.max_bytes,
            run.stop,
            run.kill_at_limit,
        )
        .await?;
    let mut output = output_of(done);
    if output.timed_out {
        output.stderr.clear();
    }
    Ok(output)
}

/// A run of sqlite3 on this machine, in an empty private folder with HOME in it.
async fn here(
    program: &str,
    args: &[String],
    words: &[String],
    input: Option<&str>,
    run: Run<'_>,
) -> Result<Output, String> {
    run_client(Client {
        program,
        fixed_args: args,
        words,
        env: run.env,
        child_env: &Env::new(),
        folder_paths: &[],
        home_in_work_folder: true,
        timeout: run.time_limit,
        max_bytes: run.max_bytes,
        stop: Some(run.stop),
        kill_at_limit: run.kill_at_limit,
        files: &[],
        input: input.map(|input| input.as_bytes().to_vec()),
    })
    .await
    .map_err(|error| js::system_error(&error, "spawn", &[program]))
}

/// One run of sqlite3 with `input` on its standard input: on the server through the tunnel when the entry has one, else
/// here with the program that open found.
async fn run_sqlite(
    target: &Object,
    opened: &Opened,
    input: &str,
    decided: &Object,
    run: Run<'_>,
) -> Result<Output, String> {
    if let Some(tunnel) = &opened.tunnel {
        return on_server(tunnel, &remote_words(target, decided), input, run).await;
    }
    let program = shown(&opened.extras, "program");
    here(&program, &sqlite_args(target, decided), &[], Some(input), run).await
}

/// The word that makes a statement write, or None.
fn write_word(words: &[String]) -> Option<String> {
    if writes_data(words) {
        return words.first().cloned();
    }
    called_function(words, &WRITE_FUNCTIONS, &[])
}

const NAMES: Names = Names {
    key: "sqlite",
    flag: None,
    label: "sqlt",
    word: "sqlite",
    noun: NOUN,
    count_noun: "sqlite target(s)",
};

const TOOL: Tool = Tool {
    name: "sqlite_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

/// The kind `sqlite`.
pub struct Sqlite;

impl Sqlite {
    async fn open_target(&self, target: &Object, ctx: OpenCtx<'_>) -> Result<Opened, OpenFailed> {
        let mut opened = Opened {
            target: target.clone(),
            ..Opened::default()
        };
        // On a server the trial has run the doctor check before open, and nothing of this machine is reached.
        if ctx.tunnel.is_some() {
            return Ok(opened);
        }
        if let Some(problem) = ctx.secret_files_problem.filter(|p| !p.is_empty()) {
            return Err(problem.to_owned().into());
        }
        let guarded = guard_of(&session_protected(ctx.secret_files, ctx.env)?, ctx.env)?;
        if let Some(problem) = file_problem(&shown(target, "file"), &guarded) {
            return Err(problem.reason.into());
        }
        let program = resolve_program(&paths::sqlite3_bin(ctx.env), ctx.env)?;
        let words: Vec<String> = VERSION_ARGS.iter().map(|w| (*w).to_owned()).collect();
        let run = Run {
            env: ctx.env,
            time_limit: VERSION_TIME,
            max_bytes: VERSION_MAX_BYTES,
            stop: ctx.stop.clone(),
            kill_at_limit: false,
        };
        let version = here(&program, &[], &words, None, run).await?;
        if let Some(problem) = version_problem(&version, false, *ctx.stop.borrow()) {
            return Err(problem.into());
        }
        opened.extras.insert("program".to_owned(), program.into());
        Ok(opened)
    }

    async fn checkup(&self, ctx: CheckCtx<'_>) -> Checkup {
        let not_ok = |detail: String| Checkup {
            ok: false,
            detail,
            way_out: None,
        };
        let run = || Run {
            env: ctx.env,
            time_limit: ctx.time_limit,
            max_bytes: DOCTOR_MAX_BYTES,
            stop: ctx.stop.clone(),
            kill_at_limit: true,
        };
        if let Some(tunnel) = &ctx.opened.tunnel {
            let mut words = vec![REMOTE_PROGRAM.to_owned()];
            words.extend(VERSION_ARGS.iter().map(|w| (*w).to_owned()));
            let version = match tunnel
                .run(&words, &[], ctx.time_limit, DOCTOR_MAX_BYTES, ctx.stop.clone(), true)
                .await
            {
                Ok(done) => output_of(done),
                Err(error) => return not_ok(error),
            };
            if let Some(problem) = version_problem(&version, true, *ctx.stop.borrow()) {
                return not_ok(problem);
            }
        }
        let result = match run_sqlite(&ctx.opened.target, ctx.opened, CHECK, &Object::new(), run()).await {
            Ok(result) => result,
            Err(error) => return not_ok(error),
        };
        if result.timed_out {
            return not_ok(doctor::stopped(*ctx.stop.borrow()).to_owned());
        }
        if result.exit_code != Some(0) {
            return not_ok(failure_text(result.exit_code, &result.stderr, "sqlite3"));
        }
        if js::trim(&result.stdout) != "1" {
            return not_ok("sqlite3 gave an answer that was not as expected".to_owned());
        }
        Checkup {
            ok: true,
            detail: "select 1 answered".to_owned(),
            way_out: None,
        }
    }

    fn decide_call(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        // The guard of the file first, as open ran it: the file may have become a link since.
        if target.get("onServer") != Some(&Value::Bool(true))
            && let Some(problem) = local_problem(target, env)
        {
            return thrown(problem.reason, problem.short).into();
        }
        let read = match input.as_str() {
            Some(statement) => read_statement(statement, DIALECT).map(|words| (statement, words)),
            None => Err(statement_not_text()),
        };
        let (statement, words) = match read {
            Ok(read) => read,
            Err(error) => {
                let mut decision = thrown(error.message.clone(), error.short.clone());
                if let Decision::Refused(refused) = &mut decision {
                    refused.trace = allowlist::trace_when_marking(|| allowlist::reader_trace(&error));
                }
                return decision.into();
            }
        };
        if dot_command_line(statement) {
            return thrown(DOT_COMMAND_LINE.to_owned(), "dot command".to_owned()).into();
        }
        if let Some(blocked) = blocked_statement(&words, target, DIALECT) {
            return blocked.into();
        }
        let found = sqlite_findings(statement, &words);
        let judged = decide_statement(&words, target, &found, write_word, DIALECT);
        let mut run = Object::new();
        if !judged.passed.is_empty() {
            run.insert("withoutSafe".to_owned(), true.into());
        }
        Decided {
            run,
            argv: Some(words),
            ..Decided::from(judged.decision)
        }
    }
}

impl Kind for Sqlite {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": TOOL.name,
            "description": "Run one SQL statement on a SQLite database file the user opened. The statement is checked against the target's allowlist and logged; one statement only, without comments.",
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
        "- `sqlite_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a SQLite target."
    }

    // ksproxy init writes no sqlite target.
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        check_keys(entry, &KEYS, place)?;
        let file = check_file(entry.get("file"), place)?;
        let read_only = check_read_only(entry.get("readOnly"), place)?;
        let allow = check_sql_allow(entry, place, NOUN, DIALECT)?;
        let block = check_sql_block(entry, place, DIALECT)?;
        let mut target = Object::new();
        let mut put = |key: &str, value: Value| {
            target.insert(key.to_owned(), value);
        };
        put("kind", NAMES.key.into());
        if let Some(name) = entry.get("name") {
            put("name", name.clone());
        }
        put("file", file.into());
        put("readOnly", read_only.into());
        let description = entry.get("description").filter(|d| !d.is_null());
        put("description", description.cloned().unwrap_or_else(|| "".into()));
        put("allow", json!(allow));
        put("block", json!(block));
        let review = check_review(entry, place, ctx.reviewers, &Allow::Rules(allow), false)?;
        target.extend(review);
        Ok(target)
    }

    fn opening_message(&self, target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        let access = if read_only(target) { "read-only" } else { "read-write" };
        format!("{}, {access}", shown(target, "file"))
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(self.open_target(target, ctx))
    }

    /// A file on this machine keeps the protected list, so that each call checks the file again; a file on a server has
    /// neither a program nor the list, and says onServer, the one target that decide does not guard.
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let mut record = opened.target.clone();
        record.shift_remove("review");
        let block = record.shift_remove("block");
        if let Some(block) = block.filter(|b| b.as_array().is_some_and(|rules| !rules.is_empty())) {
            record.insert("block".to_owned(), block);
        }
        if opened.tunnel.is_some() {
            record.insert("onServer".to_owned(), true.into());
        } else {
            if let Some(program) = opened.extras.get("program") {
                record.insert("program".to_owned(), program.clone());
            }
            let protected = protected_of(session_protected(ctx.secret_files, ctx.env), ctx.secret_files);
            record.insert("protected".to_owned(), json!(protected));
        }
        record.insert("state".to_owned(), "up".into());
        if ctx.reviewed {
            record.insert("review".to_owned(), true.into());
        }
        record
    }

    /// `ksproxy check` has no session: it decides as start would.
    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        let mut target = target.clone();
        if ctx.route.is_some() {
            target.insert("onServer".to_owned(), true.into());
            return Ok(target);
        }
        if let Some(problem) = ctx.secret_files_problem.filter(|p| !p.is_empty()) {
            return Err(problem.to_owned());
        }
        let protected = session_protected(ctx.secret_files, ctx.env)?;
        target.insert("protected".to_owned(), json!(protected));
        Ok(target)
    }

    fn down_message(&self, _session_target: &Object, state: &str, _opened: &Opened) -> String {
        if state == "down" {
            "select 1 did not answer".to_owned()
        } else {
            state.to_owned()
        }
    }

    fn back_message(&self) -> &'static str {
        "select 1 answers again"
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(self.checkup(ctx))
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.decide_call(target, input, env)
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let allow = target.get("allow").and_then(Value::as_array);
        let rules: Vec<String> = allow
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut warnings = sql_rule_warnings(&rules, DIALECT).unwrap_or_default();
        warnings.extend(statement_field_warnings(
            target,
            |words| sqlite_findings(&words.join(" "), words),
            write_word,
            DIALECT,
        ));
        warnings.extend(block_rule_warnings(target, DIALECT));
        Some(warnings)
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<spans::Places> {
        places(input, DIALECT)
    }

    fn agent_section(&self, session_target: &Object) -> String {
        let name = shown(session_target, "name");
        let description = session_target.get("description").filter(|d| js::is_truthy(d));
        let description = description.map_or_else(String::new, |d| format!(" - {}", js::to_text(d)));
        let allow = Allow::read(session_target.get("allow").unwrap_or(&Value::Null));
        let tool = TOOL.name;
        let anywhere: Vec<&str> = ANYWHERE.iter().map(|(name, _)| *name).collect();
        let mut lines = vec![
            format!("### SQLite target `{name}`{description}"),
            String::new(),
            format!("- Tool: `{tool}` with `target: \"{name}\"` and one SQL statement in `query`."),
            format!(
                "- Allowed statements: {}",
                allowlist::describe_allow(&allow.unwrap_or(Allow::Rules(Vec::new())))
            ),
        ];
        lines.extend(blocked_line(session_target));
        lines.push("- One statement of plain SQL: a `;` only at the very end, no comments, no backslash, no `$`, no parameter such as `@x`, `:x` or `#x`, and no line that starts with `.`. Quote a string with single quotes and double a quote inside it; quote a name with double quotes, backticks or square brackets. A single-quoted text is a value only: where sqlite would read it as a name (`from 'users'`, `insert into t('a')`, an alias such as `select 1 'n'`) it is refused.".to_owned());
        lines.push("- In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name, a keyword such as `null`, or anything in brackets. `\\*` is the SQL star and `...` is the rest. Keywords and names are compared in lower case; a quoted string or name must match as written.".to_owned());
        lines.push(if read_only(session_target) {
            "- Read-only: sqlite3 opens the file read-only, and a statement that changes data or the schema is refused."
                .to_owned()
        } else {
            "- The user allowed changes on this target.".to_owned()
        });
        lines.push(format!(
            "- A line that starts with `.` (a command of the sqlite3 client), ATTACH and DETACH, VACUUM, a PRAGMA with a value (after `=` or in brackets; `PRAGMA name` alone is left to the rules: most such pragmas read a setting, but `optimize`, `wal_checkpoint` and `incremental_vacuum` act), the functions {}, and the names {} wherever they stand: refused unless a rule of this target writes out the word that does it; a word that `*` or `...` matched, or a part of a regex that is not written out, does not count.",
            FILE_FUNCTIONS.join(", "),
            anywhere.join(", ")
        ));
        lines.push("- The output stops at the output limit. The rights of the user that runs sqlite3 on the file are the real limit of what a statement can do.".to_owned());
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

    /// The statement the agent sent, as its input. A file of this machine is guarded once more right before the run,
    /// since a review can wait between decide and here. -safe is left out only when the decision says so.
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let done = |exit_code, stdout, stderr, output: Option<&Output>| Performed {
                exit_code,
                stdout,
                stderr,
                http_status: None,
                timed_out: output.is_some_and(|o| o.timed_out),
                truncated: output.is_some_and(|o| o.truncated),
                cut_off: output.is_some_and(|o| o.cut_off),
                own_stderr: false,
            };
            if ctx.opened.tunnel.is_none()
                && let Some(problem) = local_problem(target, ctx.env)
            {
                let stderr = format!("{}; sqlite3 did not run", problem.reason);
                return Ok(done(Some(1), String::new(), stderr, None));
            }
            let statement = ctx.input.as_str().ok_or_else(|| statement_not_text().message)?;
            let run = Run {
                env: ctx.env,
                time_limit: ctx.time_limit,
                max_bytes: ctx.max_bytes,
                stop: ctx.stop.clone(),
                kill_at_limit: true,
            };
            let output = run_sqlite(target, ctx.opened, statement, &decided.run, run).await?;
            let (stdout, stderr) = (output.stdout.clone(), output.stderr.clone());
            Ok(done(output.exit_code, stdout, stderr, Some(&output)))
        })
    }

    /// select 1; a file of this machine that the guard refuses is down with the guard's reason as its state.
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async move {
            if ctx.opened.tunnel.is_none()
                && let Some(problem) = local_problem(target, ctx.env)
            {
                return Some(problem.reason);
            }
            let run = Run {
                env: ctx.env,
                time_limit: PROBE_TIME,
                max_bytes: DOCTOR_MAX_BYTES,
                stop: ctx.stop.clone(),
                kill_at_limit: false,
            };
            let result = run_sqlite(target, ctx.opened, CHECK, &Object::new(), run).await;
            let up = result.is_ok_and(|result| result.exit_code == Some(0));
            Some(if up { "up" } else { "down" }.to_owned())
        })
    }

    // The client runs on the last server of the route; the route only carries the run.
    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Runs
    }

    fn tunnel_problem(&self, target: &Object) -> Option<String> {
        (!read_only(target)).then(|| READ_WRITE_TUNNEL.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::protected_of;

    #[test]
    fn a_record_without_the_own_folders_still_protects_the_files() {
        let files = ["/a/kube.yaml".to_owned()];
        assert_eq!(protected_of(Err("no home folder".to_owned()), &files), files);
        assert_eq!(protected_of(Ok(vec!["/b".to_owned()]), &files), ["/b"]);
    }
}
