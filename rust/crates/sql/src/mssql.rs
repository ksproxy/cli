//! src/kinds/mssql/index.js: SQL Server through Microsoft's Go sqlcmd. The statement stands in a private file of the
//! run, never on a command line.

pub mod marker;
pub mod statements;

use crate::engines::sql::{Dialect, Finding, SQLCMD_COMMANDS, first_in_brackets, read_statement};
use crate::engines::sql_service::{
    ClientCheck, Failure, Invocation, Run, SqlKind, SqlService, Tls, read_only, shown, text, thrown,
};
use crate::postgres::finding;
use ksp_base::checks::Checked;
use ksp_base::command::{Client, Output, run_client};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed, Opened,
    Performed, RecordCtx, Say, Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths, shared, spans};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

/// The first version of Microsoft's Go sqlcmd with --server-name, which a connection through a tunnel needs.
const LEAST_VERSION: [f64; 3] = [1.0, 10.0, 0.0];
const VERSION_TIME: Duration = Duration::from_secs(5);
const VERSION_MAX_BYTES: usize = 4096;
const WRONG_PROGRAM: &str = "this sqlcmd is not Microsoft's Go sqlcmd 1.10.0 or newer";
const WRONG_PROGRAM_WAY: &str =
    "install Microsoft's sqlcmd (the Go version) 1.10.0 or newer, or name it in KSPROXY_SQLCMD";
const FILE: &str = "query.sql";
/// A name in the working folder of the call that holds nothing.
const NO_CERTS: &str = "no-certs";
/// The column separator, the character itself: sqlcmd takes the first character of what -s gets, so "0x1F" would be "0".
const SEPARATOR: &str = "\u{1f}";
const READ_STARTS: [&str; 2] = ["select", "with"];
const HOME_IN_FOLDER: &[(&str, &str)] = &[("HOME", ".")];
const HOME_AND_NO_CERTS: &[(&str, &str)] = &[("HOME", "."), ("SSL_CERT_DIR", NO_CERTS)];

const TEXT_LINE: &str = "- One line of T-SQL: no comments, a `;` only at the very end. Quote a string with `'...'` or `N'...'` and double a quote inside it; quote a name with `[...]` or `\"...\"`.";
const READ_ONLY_LINE: &str = "- On this target a statement starts with SELECT or WITH and holds, outside quotes, no word that can begin a T-SQL statement, such as INSERT, EXEC, SET or FETCH; write a column of such a name as `[name]`.";
const NOTES: [&str; 2] = [
    "- A command of sqlcmd at the start of a statement (`:`, `!!`, GO, EXIT, QUIT, RESET, ED, ON ERROR) is refused.",
    "- A result has no column names, and its columns are separated by the character U+001F.",
];
const DETAIL_CHARS: i64 = 200;
/// What sqlcmd 1.11.0 prints: a server that demands encryption and gets a login without it starts a handshake that fails,
/// as "cannot read handshake packet: EOF" or with "connection reset by peer"; with -N disable sqlcmd makes no handshake
/// otherwise. A server without encryption, asked for it. A server that refuses the user or the password.
const HANDSHAKE_FAILED: &str = "TLS Handshake failed";
const NOT_ENCRYPTING: &str = "server does not support encryption";
const LOGIN_FAILED: &str = "Login failed for user ";
const LOGIN_NUMBER: &str = "(18456)";
const MAC_CA_FILE: &str = "\"caFile\" does not work for mssql on macOS: sqlcmd trusts the CAs of the keychain there; add the CA to the keychain and leave out \"caFile\"";

/// The `m` and `.` of a JavaScript expression end a line at these.
const LINE_ENDS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// The digits at the start of the text as a number, and what follows them; None without a digit.
fn number(text: &str) -> Option<(f64, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (digits, rest) = text.split_at_checked(end)?;
    Some((digits.parse().ok()?, rest))
}

/// `^Version: v(\d+)\.(\d+)\.(\d+)` at the start of the line.
fn version_of(line: &str) -> Option<[f64; 3]> {
    let (major, rest) = number(line.strip_prefix("Version: v")?)?;
    let (minor, rest) = number(rest.strip_prefix('.')?)?;
    let (patch, _) = number(rest.strip_prefix('.')?)?;
    Some([major, minor, patch])
}

/// Whether the answer to --version is that of a Go sqlcmd of `LEAST_VERSION` or newer. The ODBC sqlcmd has no --version.
pub fn sqlcmd_version(text: &str) -> bool {
    let Some(version) = text.split(LINE_ENDS).find_map(version_of) else {
        return false;
    };
    let differs = version
        .into_iter()
        .zip(LEAST_VERSION)
        .find(|(part, least)| part != least);
    differs.is_none_or(|(part, least)| part > least)
}

/// Any other sqlcmd is refused when the target opens. It runs, as every run of sqlcmd, with the working folder as HOME.
async fn check_program(check: ClientCheck<'_>) -> Result<Option<String>, Failure> {
    let result = run_client(Client {
        program: check.program,
        fixed_args: &[],
        words: &["--version".to_owned()],
        env: check.env,
        child_env: &Env::new(),
        folder_paths: HOME_IN_FOLDER,
        home_in_work_folder: false,
        timeout: VERSION_TIME,
        max_bytes: VERSION_MAX_BYTES,
        stop: Some(check.stop),
        kill_at_limit: false,
        files: &[],
        input: None,
    })
    .await;
    match result {
        Ok(result) if result.exit_code == Some(0) && sqlcmd_version(&result.stdout) => Ok(None),
        _ => Err(Failure {
            error: WRONG_PROGRAM.to_owned(),
            way_out: WRONG_PROGRAM_WAY.to_owned(),
        }),
    }
}

/// The server that the answer to select @@version names.
pub fn mssql_server(value: &str) -> Option<&'static str> {
    if value.starts_with("Microsoft SQL Azure") {
        return Some("azure");
    }
    value.starts_with("Microsoft SQL Server").then_some("sqlserver")
}

/// The options of sqlcmd for each tls: -N true encrypts and checks the certificate unless -C is there.
fn tls_args(tls: &str) -> &'static [&'static str] {
    match tls {
        "require" => &["-N", "true", "-C"],
        "verify" => &["-N", "true"],
        _ => &["-N", "disable"],
    }
}

/// sqlcmd with fixed options. The statement stands alone on the first line of a private file, so that nothing of it is on
/// a command line; the file then ends the batch and prints a marker (marker.rs). -x turns the variables of sqlcmd off.
/// HOME is the working folder, so that no saved settings of sqlcmd are read, which would replace the password. Through a
/// tunnel sqlcmd dials the tunnel and logs in and checks the certificate under the real name (--server-name).
/// `SSL_CERT_FILE` names the CA file of the target, else the bundle of the extra CAs.
pub fn sqlcmd_invocation(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
    let (host, port) = run.tunnel.map_or_else(
        || (shown(target, "host"), shown(target, "port")),
        |(host, port)| (host.to_owned(), port.to_string()),
    );
    let tls = text(target, "tls").unwrap_or_default();
    let ca_file = target.get("caFile").filter(|file| !file.is_null()).map(js::to_text);
    let ca = (tls == "verify")
        .then(|| ca_file.or_else(|| run.ca_bundle.map(str::to_owned)))
        .flatten();
    let mut fixed: Vec<String> = vec!["-S".into(), format!("tcp:{host},{port}")];
    let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    fixed.extend([
        "-U".to_owned(),
        shown(target, "user"),
        "-d".to_owned(),
        shown(target, "database"),
    ]);
    fixed.extend(words(&["-x", "-b", "-l", "5"]));
    fixed.extend(words(tls_args(tls)));
    if run.tunnel.is_some() {
        fixed.extend(["--server-name".to_owned(), shown(target, "host")]);
    }
    fixed.extend(words(&["-k", "1", "-s", SEPARATOR, "-y", "0", "-i", FILE]));
    let mut env = Env::new();
    env.insert("SQLCMDUSER".to_owned(), shown(target, "user"));
    if let Some(password) = run.password {
        env.insert("SQLCMDPASSWORD".to_owned(), password.to_owned());
    }
    env.extend(ca.map(|ca| ("SSL_CERT_FILE".to_owned(), ca)));
    // Go reads the folders of the system beside SSL_CERT_FILE; with a caFile they are one that holds nothing.
    let folder_paths = if target.get("caFile") == Some(&Value::Null) {
        HOME_IN_FOLDER
    } else {
        HOME_AND_NO_CERTS
    };
    Invocation {
        fixed_args: fixed,
        words: Vec::new(),
        child_env: env,
        folder_paths,
        files: vec![(
            FILE,
            format!("{statement}\nGO\nprint N'{}'\nGO\n", marker::new_marker()),
        )],
        ..Invocation::default()
    }
}

/// A password in a row, where that is not the password as it is: -k 1 prints a space for a control character, FOR JSON
/// writes it as JSON with a "/" as "\/", and FOR XML writes its own entities.
pub fn mssql_printed_forms(password: &str) -> Vec<String> {
    let control = |c: char| c <= '\u{1f}' || c == '\u{7f}';
    let spaced: String = password.chars().map(|c| if control(c) { ' ' } else { c }).collect();
    let json = shared::json_forms(&[password]);
    let slashed: Vec<String> = json.iter().map(|form| form.replace('/', "\\/")).collect();
    let mut xml = String::new();
    for c in password.chars() {
        match c {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '"' => xml.push_str("&quot;"),
            c => xml.push(c),
        }
    }
    let mut forms: Vec<String> = Vec::new();
    for form in std::iter::once(spaced).chain(json).chain(slashed).chain([xml]) {
        if form != password && !forms.contains(&form) {
            forms.push(form);
        }
    }
    forms
}

/// The commands of sqlcmd that the words start with, as the text names them, or None. sqlcmd runs them on this machine,
/// so no rule opens them.
fn client_command(words: &[String]) -> Option<String> {
    let starts = |command: &&&[&str]| {
        let mut words = words.iter();
        command
            .iter()
            .all(|&start| words.next().is_some_and(|word| word == start))
    };
    let command = SQLCMD_COMMANDS.iter().find(starts)?;
    Some(command.join(if command.first() == Some(&"!") { "" } else { " " }))
}

/// SQL Server has no read-only setting, and T-SQL needs no ";" between two statements. So on a read-only target a text
/// starts with SELECT or WITH, also in brackets, and holds, outside quotes, no word that can begin another statement.
/// The word that the refusal names, or None.
pub fn mssql_writing(words: &[String]) -> Option<String> {
    let first = first_in_brackets(words).or_else(|| words.first().map(String::as_str))?;
    if !READ_STARTS.contains(&first) {
        return Some(first.to_owned());
    }
    let at = statements::statements_at(words).into_iter().next()?;
    words.get(*at.first()?).cloned()
}

/// The fixed list of the kind: a statement word that can start a second statement, which a rule passes only by writing
/// it out.
pub fn mssql_findings(words: &[String]) -> Vec<Finding> {
    let found = statements::second_statements(words).into_iter();
    found
        .map(|at| {
            let named: Vec<&str> = at.iter().filter_map(|&i| words.get(i).map(String::as_str)).collect();
            let reason = format!(
                "\"{}\" can start a second statement, and no rule of this target names it",
                named.join(" ")
            );
            finding(&at, reason, "second statement")
        })
        .collect()
}

/// The line of the agent notes about the text of a statement, and for a read-only target what it refuses.
fn text_line(target: &Object) -> String {
    if read_only(target) {
        format!("{TEXT_LINE}\n{READ_ONLY_LINE}")
    } else {
        TEXT_LINE.to_owned()
    }
}

/// What a failed doctor check says after its verdict: the first line that sqlcmd printed, which holds the reason of the
/// server, without control characters, cut to `DETAIL_CHARS`, and with every secret hidden, a user from a variable too.
pub fn failure_line(target: &Object, result: &Output, secrets: &Env) -> Option<String> {
    if result.exit_code == Some(0) {
        return None;
    }
    let mut whole = format!("{}{}", result.stderr, result.stdout);
    // In the order of the JavaScript object, that of the target's secrets: the user's variable, then the password's. It
    // shows where one value is a part of the other.
    let first: Vec<&String> = ["userEnv", "passwordEnv"]
        .iter()
        .filter_map(|key| secrets.get_key_value(text(target, key)?).map(|(name, _)| name))
        .collect();
    let others = secrets.keys().filter(|name| !first.contains(name));
    for value in first.iter().copied().chain(others).filter_map(|name| secrets.get(name)) {
        let forms = std::iter::once(value.clone()).chain(mssql_printed_forms(value));
        for form in forms.filter(|form| !form.is_empty()) {
            whole = whole.replace(&form, "[hidden]");
        }
    }
    let control = |c: &char| *c <= '\u{1f}' || ('\u{7f}'..='\u{9f}').contains(c);
    whole.split('\n').find_map(|part| {
        let clean: String = part.chars().filter(|c| !control(c)).collect();
        let line = js::trim(&clean);
        (!line.is_empty()).then(|| js::slice(line, 0, Some(DETAIL_CHARS)))
    })
}

/// The errors of sqlcmd stand on its standard output, so the text of a failed run is both streams. A refused login is
/// named in the words that the doctor check knows.
pub fn sqlcmd_error_text(result: &Output) -> String {
    let text = format!("{}{}", result.stderr, result.stdout);
    let refused = text.split(LINE_ENDS).any(|line| {
        let after = line.split_once(LOGIN_FAILED).map(|(_, after)| after);
        after.is_some_and(|after| after.contains(LOGIN_NUMBER))
    });
    if refused {
        format!("authentication failed\n{text}")
    } else {
        text
    }
}

/// Why a target is skipped that asks for no TLS of a server that demands it, or for TLS of a server without it; None for
/// every other failure.
pub fn sqlcmd_failure(result: &Output, target: &Object) -> Option<Failure> {
    let failure = |error: &str, way_out: String| {
        Some(Failure {
            error: error.to_owned(),
            way_out,
        })
    };
    if text(target, "tls") == Some("off") {
        if !result.stdout.contains(HANDSHAKE_FAILED) {
            return None;
        }
        let way = "set \"tls\" to \"require\", or to \"verify\" with \"caFile\"";
        return failure("the server demands encryption", way.to_owned());
    }
    if !result.stdout.contains(NOT_ENCRYPTING) {
        return None;
    }
    let tls = shown(target, "tls");
    failure(
        "the server does not offer TLS",
        format!("\"tls\" is \"{tls}\", which needs TLS"),
    )
}

/// The decision of the shared kind, after one of its own: a command of sqlcmd is refused before any rule. A statement
/// that the reader refuses goes to the shared kind, which says why.
fn decide(target: &Object, input: &Value, env: &Env) -> Decided {
    let words = input
        .as_str()
        .and_then(|input| read_statement(input, Dialect::Tsql).ok());
    match words.as_deref().and_then(client_command) {
        Some(command) => Decided::from(thrown(
            format!("\"{command}\" is a command of sqlcmd, not SQL"),
            "client command".to_owned(),
        )),
        None => SERVICE.decide(target, input, env),
    }
}

/// On macOS sqlcmd reads no CA file: it checks a certificate against the keychain, so a caFile would not keep it from
/// trusting another CA. A target with one is refused there, at open and wherever ksproxy says what open would refuse.
pub fn mac_ca_file_problem(target: &Object, platform: &str) -> Option<&'static str> {
    (platform == "darwin" && target.get("caFile") != Some(&Value::Null)).then_some(MAC_CA_FILE)
}

/// Nor does sqlcmd get the bundle of the extra CAs there, so that no text of the kind names them.
fn reaching<'a>(bundle: Option<&'a str>, platform: &str) -> Option<&'a str> {
    bundle.filter(|_| platform != "darwin")
}

/// A way out of the shared kind that names caFile, which a target on macOS cannot have, said for the keychain.
fn mac_way_out(way_out: &str) -> String {
    let keychain = way_out.replacen(
        "name the CA that signed it in \"caFile\"",
        "add the CA that signed it to the keychain",
        1,
    );
    keychain.replacen(", or to \"verify\" with \"caFile\"", ", or to \"verify\"", 1)
}

/// What differs from the other SQL kinds.
struct Server;

static SERVICE: SqlService<Server> = SqlService(Server);

static NAMES: Names = Names {
    key: "mssql",
    flag: None,
    label: "ms",
    word: "mssql",
    noun: "mssql target",
    count_noun: "mssql target(s)",
};

static TOOL: Tool = Tool {
    name: "mssql_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

impl SqlKind for Server {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn title(&self) -> &'static str {
        "SQL Server"
    }

    fn tool_bullet(&self) -> &'static str {
        "- `mssql_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a SQL Server target."
    }

    fn dialect(&self) -> Dialect {
        Dialect::Tsql
    }

    fn default_port(&self) -> u16 {
        1433
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "invoices-db",
            "host": "sql.internal",
            "port": 1433,
            "database": "invoices",
            "user": "agent_ro",
            "passwordEnv": "INVOICES_DB_PASSWORD",
            "description": "invoices database, read-only",
            "allow": ["select \\* from dbo.invoices where id = *", "select count(\\*) from dbo.invoices"],
        });
        match sample {
            Value::Object(entry) => vec![entry],
            _ => Vec::new(),
        }
    }

    fn findings(&self, words: &[String]) -> Vec<Finding> {
        mssql_findings(words)
    }

    fn program(&self, _target: &Object, env: &Env) -> String {
        paths::sqlcmd_bin(env)
    }

    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        sqlcmd_invocation(target, statement, run)
    }

    fn version_query(&self) -> &'static str {
        "select @@version"
    }

    fn server_in(&self, stdout: &str) -> Option<&'static str> {
        mssql_server(stdout)
    }

    /// "off" is what an entry without tls and caFile gets; it is no value that an entry can write.
    fn tls(&self) -> Tls {
        Tls {
            modes: &["verify", "require"],
            by_default: "off",
            with_ca_file: "verify",
        }
    }

    fn read_only_setting(&self) -> bool {
        false
    }

    fn passed(&self, exit_code: i32, stdout: &str, _stderr: &str) -> Option<bool> {
        Some(marker::passed(exit_code, stdout))
    }

    fn clean_stdout(&self, stdout: String) -> String {
        marker::clean_stdout(stdout)
    }

    fn not_holding(&self) -> &'static [&'static str] {
        &[]
    }

    fn printed_forms(&self, password: &str) -> Vec<String> {
        mssql_printed_forms(password)
    }

    fn notes(&self) -> Vec<String> {
        NOTES.iter().map(|note| (*note).to_owned()).collect()
    }

    fn writing(&self, words: &[String]) -> Option<String> {
        mssql_writing(words)
    }

    fn error_text<'a>(&self, result: &'a Output) -> Cow<'a, str> {
        sqlcmd_error_text(result).into()
    }

    fn doctor_advice<'a>(&'a self, check: ClientCheck<'a>, result: &'a Output) -> Boxed<'a, Option<String>> {
        let line = failure_line(check.target, result, check.secrets);
        Box::pin(async move { line })
    }

    fn open_failure(&self, result: &Output, target: &Object) -> Option<Failure> {
        sqlcmd_failure(result, target)
    }

    fn text_line(&self, target: &Object) -> String {
        text_line(target)
    }

    fn client_family<'a>(&'a self, check: ClientCheck<'a>) -> Boxed<'a, Result<Option<String>, Failure>> {
        Box::pin(check_program(check))
    }
}

/// The kind `mssql`: the shared SQL kind, but for the commands of sqlcmd and a caFile on macOS.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mssql;

impl Mssql {
    pub fn opening_message_on(self, target: &Object, bundle: Option<&str>, platform: &str) -> String {
        SERVICE.opening_message(target, reaching(bundle, platform))
    }

    pub fn open_on<'a>(
        self,
        target: &'a Object,
        mut ctx: OpenCtx<'a>,
        platform: &'a str,
    ) -> Boxed<'a, Result<Opened, OpenFailed>> {
        if let Some(problem) = mac_ca_file_problem(target, platform) {
            return Box::pin(async move { Err(OpenFailed::from(problem.to_owned())) });
        }
        ctx.extra_ca_bundle = reaching(ctx.extra_ca_bundle, platform);
        if platform == "darwin" {
            let said = ctx.say.clone();
            let say: Say = Arc::new(move |line, verbose| said(&mac_way_out(line), verbose));
            ctx.say = say;
        }
        SERVICE.open(target, ctx)
    }

    pub fn doctor_on<'a>(self, mut ctx: CheckCtx<'a>, platform: &'a str) -> Boxed<'a, Checkup> {
        if let Some(problem) = mac_ca_file_problem(&ctx.opened.target, platform) {
            return Box::pin(async move {
                Checkup {
                    ok: false,
                    detail: problem.to_owned(),
                    way_out: None,
                }
            });
        }
        ctx.extra_ca_bundle = reaching(ctx.extra_ca_bundle, platform);
        Box::pin(async move {
            let mut result = SERVICE.doctor(ctx).await;
            if platform == "darwin" {
                result.way_out = result.way_out.as_deref().map(mac_way_out);
            }
            result
        })
    }

    pub fn value_problem_on(self, target: &Object, secrets: &Env, tunnelled: bool, platform: &str) -> Option<String> {
        let problem = mac_ca_file_problem(target, platform).map(str::to_owned);
        problem.or_else(|| SERVICE.value_problem(target, secrets, tunnelled))
    }

    /// For ksproxy check, which decides from the rules alone for every other target.
    pub fn for_check_on(self, target: &Object, platform: &str) -> Result<Object, String> {
        match mac_ca_file_problem(target, platform) {
            Some(problem) => Err(problem.to_owned()),
            None => Ok(target.clone()),
        }
    }
}

impl Kind for Mssql {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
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
        self.opening_message_on(target, extra_ca_bundle, paths::PLATFORM)
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        self.open_on(target, ctx, paths::PLATFORM)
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
        self.doctor_on(ctx, paths::PLATFORM)
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        decide(target, input, env)
    }

    fn for_check(&self, target: &Object, _: &ForCheckCtx<'_>) -> Result<Object, String> {
        self.for_check_on(target, paths::PLATFORM)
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
        self.value_problem_on(target, secrets, tunnelled, paths::PLATFORM)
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
