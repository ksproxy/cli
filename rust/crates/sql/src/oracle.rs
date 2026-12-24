//! src/kinds/oracle/index.js: Oracle through sqlplus of the Instant Client. sqlplus reads everything on its standard
//! input, so neither the password nor the statement is on a command line. sqlplus takes no CA file, only an Oracle
//! wallet, so with tls ksproxy makes the TLS connection itself and sqlplus speaks plain TCP to the relay of the run.

use crate::engines::sql::{
    Dialect, Finding, ORACLE_LINE_BYTES, ORACLE_SERVER_STARTS, for_update_at, inline_routine_at, sequence_next_at,
};
use crate::engines::sql_service::relay::Choice;
use crate::engines::sql_service::{
    Ask, ClientCheck, Failure, Invocation, Run, SqlKind, SqlService, Tls, read_only, shown, text, thrown, writes_data,
};
use ksp_base::allowlist::{self, AllowError, Decision};
use ksp_base::checks::{Checked, InventoryError};
use ksp_base::command::Output;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, own, paths, shared, spans};
use serde_json::{Value, json};
use std::time::Duration;

static NAMES: Names = Names {
    key: "oracle",
    flag: None,
    label: "ora",
    word: "oracle",
    noun: "oracle target",
    count_noun: "oracle target(s)",
};

static TOOL: Tool = Tool {
    name: "oracle_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

const MAX_PASSWORD_BYTES: usize = 1024;
const MAX_NAME: usize = 128;
/// The settings of a call, sent before CONNECT and again after it: glogin.sql of the program's folder runs after each
/// CONNECT and can change any of them.
const SETTINGS: [&str; 12] = [
    "SET DEFINE OFF",
    "SET CMDSEP OFF",
    "SET SQLTERMINATOR \";\"",
    "SET MARKUP CSV ON QUOTE ON",
    "SET NUMWIDTH 50",
    "SET NUMFORMAT TM9",
    "SET LONG 32000",
    "SET LONGCHUNKSIZE 32000",
    "SET TAB OFF",
    "SET PAGESIZE 0",
    "SET TRIMOUT ON",
    "SET FEEDBACK 6",
];
/// Without the feedback, so that no "Transaction set." stands before the rows.
const READ_ONLY: [&str; 3] = ["SET FEEDBACK OFF", "SET TRANSACTION READ ONLY;", "SET FEEDBACK 6"];
/// Read in place of the sqlnet.ora of any installation: names as host:port/service only, and no trace files.
const SQLNET: &str = "NAMES.DIRECTORY_PATH=(EZCONNECT)\nDIAG_ADR_ENABLED=OFF\n";
const MARK: &str = "ksproxy-done-";
/// The bytes of the random part of the mark, each of them two hex digits.
const MARK_BYTES: usize = 16;

// A database whose character set is not Unicode turns some characters into a quote when it reads a statement, so that a
// quoted text can end in another place than ksproxy sees. The server is asked at open which they are: its character set
// (a row CS...) and each code point from 128 on that it turns into ' or " (a row Q...), a character above U+FFFF as
// its two halves. A database with AL32UTF8 or UTF8 is asked for none.
const ASCII_END: u32 = 128;
const QUOTE_QUESTION: &str = concat!(
    "select 'CS' || value from nls_database_parameters where parameter = 'NLS_CHARACTERSET' union all select 'Q' || n from ",
    "(select level + 127 n from dual connect by level <= case when (select value from nls_database_parameters where parameter = 'NLS_CHARACTERSET') in ('AL32UTF8', 'UTF8') then 1 else 1113984 end) ",
    "where n not between 55296 and 57343 and (select value from nls_database_parameters where parameter = 'NLS_CHARACTERSET') not in ('AL32UTF8', 'UTF8') ",
    r#"and instr(translate(to_char(unistr('\' || to_char(case when n < 65536 then n else 55296 + trunc((n - 65536) / 1024) end, 'FM0XXX') || case when n >= 65536 then '\' || to_char(56320 + mod(n - 65536, 1024), 'FM0XXX') end)), '"', ''''), '''') > 0"#,
);
const QUESTION: Duration = Duration::from_secs(15);
const CHECK_NOTE: &str = "note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a running ksproxy refuses one that it does";

/// The end of a line of a multiline pattern of JavaScript.
fn js_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// The answer of the database to QUOTE_QUESTION: `{ characterSet, quotes }` or `{ unknown: true }`.
async fn quote_characters(ask: &dyn Ask) -> Value {
    let result = ask.ask(QUOTE_QUESTION, QUESTION).await;
    let set = js_lines(&result.stdout).find_map(|line| {
        let set = line.strip_prefix("\"CS")?.strip_suffix('"')?;
        (!set.is_empty() && set.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(set)
    });
    let Some(set) = set.filter(|_| result.exit_code == Some(0) && !result.truncated) else {
        return json!({ "unknown": true });
    };
    let quotes: Vec<Value> = js_lines(&result.stdout)
        .filter_map(|line| {
            let digits = line.strip_prefix("\"Q")?.strip_suffix('"')?;
            let all = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            all.then(|| digits.parse().ok().map(js::number)).flatten()
        })
        .collect();
    json!({ "characterSet": set, "quotes": quotes })
}

/// The refusal of a character that the database reads as a quote, wherever it stands in the statement; when the database
/// could not say which those are, of every character outside ASCII. A target that was never opened (ksproxy check) has no
/// answer and no state, and is not judged here.
fn character_refusal(target: &Object, statement: &str) -> Option<AllowError> {
    if !target.contains_key("kept") && !target.contains_key("state") {
        return None;
    }
    let kept = target.get("kept").and_then(Value::as_object);
    let quotes = kept.and_then(|kept| kept.get("quotes"));
    let mut at = 0;
    for character in statement.chars() {
        let code = u32::from(character);
        let message = match quotes {
            None if code >= ASCII_END => Some(
                "a character outside ASCII is not allowed: ksproxy could not ask the database which characters it reads as a quote"
                    .to_owned(),
            ),
            Some(Value::Array(quotes)) if quotes.iter().any(|q| q.as_f64() == Some(f64::from(code))) => {
                let set = kept.and_then(|kept| kept.get("characterSet"));
                let set = set.map_or_else(|| "undefined".to_owned(), js::to_text);
                Some(format!(
                    "the character U+{code:04X} is not allowed: the database has the character set {set} and reads it as a quote"
                ))
            }
            _ => None,
        };
        if let Some(message) = message {
            return Some(AllowError {
                message,
                short: "character not allowed".to_owned(),
                at: Some(at),
            });
        }
        at += character.len_utf16();
    }
    None
}

/// The statement as sqlplus gets it: one line that ends with one ";".
fn statement_line(statement: &str) -> String {
    let trimmed = js::trim(statement);
    let line = trimmed.strip_suffix(';').unwrap_or(trimmed);
    format!("{};", js::trim_end(line))
}

fn starts_on_server(words: &[String]) -> bool {
    ORACLE_SERVER_STARTS.iter().any(|start| {
        start
            .iter()
            .enumerate()
            .all(|(i, word)| words.get(i).is_some_and(|w| w == word))
    })
}

/// The word by which a statement writes or locks, for a read-only target: any first word but SELECT and WITH, then FOR
/// UPDATE, a function or procedure written after WITH, NEXTVAL of a sequence, which moves it in a read-only transaction
/// too, and what writes_data finds. A statement that sqlplus keeps for itself is refused before, on every target.
fn oracle_writing(words: &[String]) -> Option<String> {
    if !starts_on_server(words) {
        return None;
    }
    let first = words.first()?;
    if first != "select" && first != "with" {
        return Some(first.clone());
    }
    if !for_update_at(words).is_empty() {
        return Some("for update".to_owned());
    }
    if let Some(&[_, routine]) = inline_routine_at(words).first() {
        return Some(format!(
            "with {}",
            words.get(routine).map_or("undefined", String::as_str)
        ));
    }
    if !sequence_next_at(words).is_empty() {
        return Some("nextval".to_owned());
    }
    writes_data(words).then(|| first.clone())
}

/// What sqlplus would not run as it is read, on every target and whatever the rules say: a first word of its own, and a
/// line that is too long for it, which it drops or cuts.
fn sqlplus_refusal(words: &[String], statement: &str) -> Option<AllowError> {
    if !starts_on_server(words) {
        let first = words.first().map_or("undefined", String::as_str);
        return Some(AllowError::new(
            format!("\"{first}\" does not start a statement that sqlplus sends to the database"),
            "client command",
        ));
    }
    let bytes = statement_line(statement).len();
    (bytes > ORACLE_LINE_BYTES).then(|| {
        AllowError::new(
            format!(
                "an oracle statement is at most {ORACLE_LINE_BYTES} bytes with its \";\", and this one is {bytes}: sqlplus cannot read a longer line"
            ),
            "statement too long",
        )
    })
}

/// The variable that lets sqlplus of the Instant Client find its libraries, which stand in the folder of the program.
/// `platform` is a name of `process.platform`.
pub fn program_env_of(folder: &str, platform: &str) -> Env {
    let name = if platform == "darwin" {
        "DYLD_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    };
    Env::from([(name.to_owned(), folder.to_owned())])
}

/// The RESEND packet by which the server process of a TCPS listener asks for a second TLS handshake on the same
/// connection: 8 bytes, type 11, with the flag 8 and everything else 0.
const RESEND_TLS: [u8; 8] = [0, 8, 0, 0, 11, 8, 0, 0];
const TYPE_REDIRECT: u8 = 5;
const TYPE_RESEND: u8 = 11;
const TLS_AGAIN_FLAG: u8 = 8;

/// What the relay does with the first bytes of a TLS session of the server: a second handshake only for that exact
/// packet. A RESEND with the flag in any other form ends the connection, and so does a REDIRECT, which would send
/// sqlplus to another address, around the relay and without TLS. Anything else is passed on.
pub fn second_handshake(bytes: &[u8]) -> Choice {
    let [_, _, _, _, kind, flags, _, _, ..] = *bytes else {
        return Choice::Wait;
    };
    if kind == TYPE_REDIRECT {
        Choice::Refuse
    } else if kind != TYPE_RESEND || flags & TLS_AGAIN_FLAG == 0 {
        Choice::Pass
    } else if *bytes == RESEND_TLS {
        Choice::Again
    } else {
        Choice::Refuse
    }
}

/// A line that is the mark of a run.
fn is_mark(line: &str) -> bool {
    line.strip_prefix(MARK).is_some_and(is_mark_hex)
}

fn is_mark_hex(hex: &str) -> bool {
    hex.len() == MARK_BYTES * 2 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A run passed when sqlplus ended with 0, the mark is the last line and no line outside a quoted value starts with
/// SP2-: an error of sqlplus itself ends with exit code 0. The output is CSV, where every value is in double quotes, a
/// quote in one is doubled, and a value may run over several lines.
pub fn passed(exit_code: Option<i32>, stdout: &str) -> bool {
    if exit_code != Some(0) {
        return false;
    }
    let (mut quoted, mut last) = (false, "");
    for line in stdout.split_inclusive('\n') {
        // Lines end with \n or \r\n; a \r at the very end stays.
        let line = line
            .strip_suffix('\n')
            .map_or(line, |l| l.strip_suffix('\r').unwrap_or(l));
        if !quoted && line.starts_with("SP2-") {
            return false;
        }
        if !quoted && !line.is_empty() {
            last = line;
        } else if quoted {
            last = "";
        }
        if line.matches('"').count() % 2 == 1 {
            quoted = !quoted;
        }
    }
    !quoted && is_mark(last)
}

/// The output without the mark at its end and without the empty lines at its start.
pub fn clean_stdout(stdout: &str) -> String {
    let body = js::trim_end(stdout);
    let before = body
        .len()
        .checked_sub(MARK.len() + MARK_BYTES * 2)
        .and_then(|at| body.split_at_checked(at))
        .filter(|(before, mark)| is_mark(mark) && (before.is_empty() || before.ends_with('\n')))
        .map(|(before, _)| before);
    before.unwrap_or(stdout).trim_start_matches('\n').to_owned()
}

fn user_sign(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$' | '#' | '-')
}

/// A user name goes unquoted into the CONNECT line, or as it is written when it is in double quotes. Oracle takes an
/// unquoted name in upper case, so a name that was quoted at CREATE USER, such as "app_ro", needs the quotes here too.
/// "$" and "#" stand in names of Oracle (C##NAME is a common user); no other sign has a meaning on that line kept out.
fn is_user(user: &str) -> bool {
    let fits = |name: &str| (1..=MAX_NAME).contains(&name.len()) && name.chars().all(user_sign);
    match user.strip_prefix('"') {
        Some(quoted) => quoted.strip_suffix('"').is_some_and(fits),
        None => fits(user) && !user.starts_with(['$', '#', '-']),
    }
}

fn is_service(service: &str) -> bool {
    (1..=MAX_NAME).contains(&service.len())
        && service.starts_with(|c: char| c.is_ascii_alphanumeric())
        && service
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// The ORA- code in a text: the first "ORA-" with five digits.
fn server_code(text: &str) -> Option<&str> {
    text.match_indices("ORA-").find_map(|(at, _)| {
        let code = text.get(at..at + 9)?;
        code.bytes().skip(4).all(|b| b.is_ascii_digit()).then_some(code)
    })
}

/// What differs from the other SQL kinds.
pub struct Client;

impl SqlKind for Client {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn title(&self) -> &'static str {
        "Oracle"
    }

    fn tool_bullet(&self) -> &'static str {
        "- `oracle_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a Oracle target."
    }

    fn dialect(&self) -> Dialect {
        Dialect::Oracle
    }

    fn default_port(&self) -> u16 {
        1521
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "erp-db",
            "host": "erp-db.internal",
            "port": 1521,
            "service": "ERPPDB1",
            "user": "agent_ro",
            "passwordEnv": "ERP_DB_PASSWORD",
            "description": "erp database, read-only",
            "allow": ["select \\* from orders where order_id = *", "select status from orders where order_id = *"],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn findings(&self, _words: &[String]) -> Vec<Finding> {
        Vec::new()
    }

    fn program(&self, _target: &Object, env: &Env) -> String {
        paths::sqlplus_bin(env)
    }

    /// The whole run on the standard input. A failed statement or a failed CONNECT ends sqlplus at once, so that no
    /// later line is read as something else (after an expired password it would read them as a new one). The mark, new
    /// for each run, is printed only when sqlplus got as far as the statement (`passed`). HOME, TMPDIR and TNS_ADMIN are
    /// the private folder of the call, which holds only sqlnet.ora. With tls sqlplus connects to the relay of the run,
    /// else through a tunnel to its loopback address; ":dedicated" keeps the server from sending the client to another
    /// address.
    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        let (host, port) = run.relay.or(run.tunnel).map_or_else(
            || (shown(target, "host"), shown(target, "port")),
            |(host, port)| (host.to_owned(), port.to_string()),
        );
        let read_only = read_only(target);
        let user = shown(target, "user");
        let service = shown(target, "service");
        let password = run.password.unwrap_or("undefined");
        let connect = format!("CONNECT {user}/\"{password}\"@//{host}:{port}/{service}:dedicated");
        // Random bytes are there on every system that runs this; without them no mark would be seen.
        let mark = paths::random_hex(MARK_BYTES).unwrap_or_default();
        let prompt = format!("PROMPT {MARK}{mark}");
        let line = statement_line(statement);
        let mut lines = vec![
            "WHENEVER SQLERROR EXIT FAILURE ROLLBACK",
            "WHENEVER OSERROR EXIT FAILURE ROLLBACK",
        ];
        lines.extend(SETTINGS);
        lines.push(&connect);
        lines.extend(SETTINGS);
        if read_only {
            lines.extend(READ_ONLY);
        }
        lines.extend([line.as_str(), &prompt]);
        lines.push(if read_only { "EXIT ROLLBACK" } else { "EXIT COMMIT" });
        lines.push("");
        Invocation {
            fixed_args: ["-S", "-L", "-R", "3", "/nolog"].map(str::to_owned).to_vec(),
            words: Vec::new(),
            child_env: Env::from([("NLS_LANG".to_owned(), "AMERICAN_AMERICA.AL32UTF8".to_owned())]),
            folder_paths: &[("HOME", "."), ("TMPDIR", "."), ("TNS_ADMIN", ".")],
            input: Some(lines.join("\n").into_bytes()),
            files: vec![("sqlnet.ora", SQLNET.to_owned())],
        }
    }

    fn version_query(&self) -> &'static str {
        "select banner from v$version"
    }

    fn server_in(&self, stdout: &str) -> Option<&'static str> {
        js_lines(stdout)
            .any(|line| line.starts_with("\"Oracle "))
            .then_some("oracle")
    }

    fn doctor_query(&self) -> &'static str {
        "select 1 from dual"
    }

    fn database_key(&self) -> &'static str {
        "service"
    }

    fn check_database(&self, value: Option<&Value>, at: &str) -> Checked<Value> {
        let service = value.and_then(Value::as_str).filter(|s| is_service(s));
        service.map(Value::from).ok_or_else(|| {
            InventoryError(format!(
                "{at}: must be 1 to 128 letters, digits, \"_\", \"-\" and \".\", starting with a letter or a digit"
            ))
        })
    }

    fn check_user(&self, value: Option<&Value>, at: &str) -> Checked<String> {
        let user = value.and_then(Value::as_str).filter(|u| is_user(u));
        user.map(str::to_owned).ok_or_else(|| {
            InventoryError(format!(
                "{at}: must be 1 to 128 letters, digits, \"_\", \"-\", \".\", \"$\" and \"#\", not starting with \"-\", \"$\" or \"#\", or such characters in double quotes"
            ))
        })
    }

    /// Left out is a plain connection, "off", which an entry cannot write.
    fn tls(&self) -> Tls {
        Tls {
            modes: &["verify", "require"],
            by_default: "off",
            with_ca_file: "verify",
        }
    }

    fn relay(&self, target: &Object) -> bool {
        text(target, "tls") != Some("off")
    }

    fn second_handshake(&self) -> Option<fn(&[u8]) -> Choice> {
        Some(second_handshake)
    }

    fn writing(&self, words: &[String]) -> Option<String> {
        oracle_writing(words)
    }

    /// sqlplus prints its errors on standard output, the relay of ksproxy on standard error.
    fn error_text<'a>(&self, result: &'a Output) -> &'a str {
        if result.stderr.is_empty() {
            &result.stdout
        } else {
            &result.stderr
        }
    }

    fn program_env(&self, folder: &str) -> Env {
        program_env_of(folder, if cfg!(target_os = "macos") { "darwin" } else { "linux" })
    }

    fn at_open<'a>(&'a self, ask: &'a dyn Ask, _target: &'a Object) -> Boxed<'a, Option<Value>> {
        Box::pin(async move { Some(quote_characters(ask).await) })
    }

    fn passed(&self, exit_code: i32, stdout: &str, _stderr: &str) -> Option<bool> {
        Some(passed(Some(exit_code), stdout))
    }

    fn clean_stdout(&self, stdout: String) -> String {
        clean_stdout(&stdout)
    }

    fn not_holding(&self) -> &'static [&'static str] {
        &[]
    }

    /// Refuses, when the target opens, a password that the CONNECT line cannot hold.
    fn client_family<'a>(&'a self, check: ClientCheck<'a>) -> Boxed<'a, Result<Option<String>, Failure>> {
        Box::pin(async move {
            let password = check.secrets.get(&shown(check.target, "passwordEnv"));
            let password = password.map(String::as_str).unwrap_or_default();
            if !password.contains(['"', '\r', '\n', '\0']) && password.len() <= MAX_PASSWORD_BYTES {
                return Ok(None);
            }
            Err(Failure {
                error: "sqlplus cannot take this password".to_owned(),
                way_out: format!(
                    "change the password of the user: sqlplus takes none with a double quote, a line end or a NUL, or over {MAX_PASSWORD_BYTES} bytes"
                ),
            })
        })
    }

    /// The ORA- code of a failed check.
    fn doctor_advice<'a>(&'a self, _check: ClientCheck<'a>, result: &'a Output) -> Boxed<'a, Option<&'static str>> {
        Box::pin(async move {
            let code = server_code(&result.stdout).filter(|_| result.exit_code != Some(0));
            code.map(own::intern)
        })
    }

    fn printed_forms(&self, password: &str) -> Vec<String> {
        shared::json_forms(&[password])
    }

    fn text_line(&self, _target: &Object) -> String {
        "- One statement of plain SQL on one line: a `;` only at the very end, no comments, no backslash outside a quoted text, no prefixed strings such as `q'[...]'`. Quote a string with single quotes and double a quote inside it. `$` and `#` may stand inside a name (`v$session`).".to_owned()
    }

    fn notes(&self) -> Vec<String> {
        vec![
            format!(
                "- Oracle: the line is at most {ORACLE_LINE_BYTES} bytes with its `;`. Only a statement that sqlplus sends to the database runs: no PL/SQL block and no command of sqlplus such as DESCRIBE. A read-only target takes SELECT and WITH only, without FOR UPDATE and without NEXTVAL."
            ),
            "- The result is CSV with a line of column names; a value may run over several lines.".to_owned(),
        ]
    }
}

static SERVICE: SqlService<Client> = SqlService(Client);

/// The kind: the shared SQL kind, with the refusals of a character and of sqlplus after its decision, and the line of
/// `ksproxy check`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Oracle;

impl Kind for Oracle {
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

    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String {
        SERVICE.opening_message(target, extra_ca_bundle)
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        SERVICE.open(target, ctx)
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
        SERVICE.doctor(ctx)
    }

    /// As the shared kind decides, then the refusals of a character and of sqlplus, for a statement that the reader and
    /// the block list passed.
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        let decided = SERVICE.decide(target, input, env);
        let (Some(words), Some(statement)) = (&decided.argv, input.as_str()) else {
            return decided;
        };
        let Some(error) = character_refusal(target, statement).or_else(|| sqlplus_refusal(words, statement)) else {
            return decided;
        };
        let mut refused = thrown(error.message.clone(), error.short.clone());
        if let Decision::Refused(refusal) = &mut refused {
            refusal.trace = allowlist::trace_when_marking(|| allowlist::reader_trace(&error));
        }
        Decided::from(refused)
    }

    /// `ksproxy check` decides without the database, and says so for a statement where that matters.
    fn check_extra(&self, _target: &Object, decided: &Decided) -> Vec<String> {
        let words = decided.argv.iter().flatten();
        if words.flat_map(|word| word.chars()).any(|c| !c.is_ascii()) {
            vec![CHECK_NOTE.to_owned()]
        } else {
            Vec::new()
        }
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        SERVICE.rule_warnings(target)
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
        SERVICE.perform(target, decided, ctx)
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
